//! expr — evaluate expressions (GNU expr compatible).
#![forbid(unsafe_code)]

mod base_map;
mod classes;
use base_map::base_letter;
use classes::class_member;

pub fn is_utf8_locale() -> bool {
    if AIX_C_LOCALE.load(std::sync::atomic::Ordering::Relaxed) {
        return false;
    }
    static UTF8: OnceLock<bool> = OnceLock::new();
    *UTF8.get_or_init(|| {
        if let Ok(out) = std::process::Command::new("locale")
            .arg("charmap")
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
        {
            if out.status.success() {
                let cs = String::from_utf8_lossy(&out.stdout).to_ascii_uppercase();
                let cs = cs.trim();
                if cs.contains("UTF-8") || cs.contains("UTF8") {
                    return true;
                }
                if !cs.is_empty() {
                    return false;
                }
            }
        }
        for var in ["LC_ALL", "LC_CTYPE", "LANG"] {
            if let Ok(v) = std::env::var(var) {
                if v.is_empty() {
                    continue;
                }
                let u = v.to_ascii_uppercase();
                return u.contains("UTF-8") || u.contains("UTF8");
            }
        }
        false
    })
}

fn unibyte_locale() -> bool {
    !is_utf8_locale()
}

// quotearg: faithful port of quotearg_buffer_restyled for the styles
// pathchk needs (shell_escape+colon, shell_escape_always, locale).
// ------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum QStyle {
    /// Resolved shell_always_quoting_style (all shell styles resolve
    /// to this inside quotearg_buffer_restyled).
    ShellAlways,
    /// c_quoting_style (single-quote restyle).
    CQuote,
    /// locale_quoting_style.
    Locale,
}

struct QState {
    out: Vec<u8>,
    elide: bool,
    style: QStyle,
    escaping: bool,
    pending_shell_escape_end: bool,
    encountered_single_quote: bool,
    all_compat: bool,
    unibyte: bool,
    qtt_colon: bool,
}

impl QState {
    #[inline]
    fn store(&mut self, c: u8) {
        self.out.push(c);
    }

    /// START_ESC — Err means C `goto force_outer_quoting_style`.
    fn start_esc(&mut self) -> Result<(), ()> {
        if self.elide {
            return Err(());
        }
        self.escaping = true;
        if self.style == QStyle::ShellAlways && !self.pending_shell_escape_end {
            self.store(b'\'');
            self.store(b'$');
            self.store(b'\'');
            self.pending_shell_escape_end = true;
        }
        self.store(b'\\');
        Ok(())
    }

    /// END_ESC — runs before every store_c.
    fn end_esc(&mut self) {
        if self.pending_shell_escape_end && !self.escaping {
            self.store(b'\'');
            self.store(b'\'');
            self.pending_shell_escape_end = false;
        }
    }
}

/// UTF-8 quote marks for locale_quoting_style (gettext_quote fallback).
fn locale_quotes() -> (&'static [u8], &'static [u8]) {
    if is_utf8_locale() {
        ("\u{2018}".as_bytes(), "\u{2019}".as_bytes())
    } else {
        (b"'", b"'")
    }
}

/// scan one char / multibyte sequence: (length, printable)
fn scan_mb(arg: &[u8], i: usize, unibyte: bool) -> (usize, bool) {
    if unibyte {
        let c = arg[i];
        return (1, (0x20..=0x7e).contains(&c));
    }
    let rest = &arg[i..];
    match std::str::from_utf8(rest) {
        Ok(s) => {
            let ch = s.chars().next().unwrap();
            (ch.len_utf8(), is_c32print(ch))
        }
        Err(e) => {
            let v = e.valid_up_to();
            if v > 0 {
                let ch = std::str::from_utf8(&rest[..v])
                    .unwrap()
                    .chars()
                    .next()
                    .unwrap();
                (ch.len_utf8(), is_c32print(ch))
            } else {
                (1, false)
            }
        }
    }
}

/// gnulib c32isprint on glibc/Linux resolves to the system iswprint(3)
/// under the (already set) locale.
fn is_c32print(ch: char) -> bool {
    !ch.is_control()
}

/// Result of one quotearg_buffer_restyled pass: output bytes plus the
/// state variables that persist across C's `goto process_input`
/// re-run (pending_shell_escape_end, encountered_single_quote,
/// all_c_and_shell_quote_compat are declared before the label in
/// coreutils 9.4's quotearg.c and therefore carry over).
#[derive(Default)]
pub struct QResult {
    out: Vec<u8>,
    pending_end: bool,
    all_compat: bool,
    encountered_sq: bool,
}

/// One pass of quotearg_buffer_restyled.
/// `pending0` seeds pending_shell_escape_end (nonzero only on the
/// C-faithful re-run after the single-quote scan pass).
/// Err(()) == C `goto force_outer_quoting_style`.
fn quotearg_pass(
    arg: &[u8],
    elide: bool,
    style: QStyle,
    qtt_colon: bool,
    pending0: bool,
) -> Result<QResult, ()> {
    let n = arg.len();
    let (left_quote, right_quote) = if style == QStyle::Locale {
        locale_quotes()
    } else {
        (&b"'"[..], &b"'"[..])
    };
    // quote_string: c/shell styles use "'" (shell) or "\"" (c);
    // locale uses right_quote.
    let quote_string: &[u8] = match style {
        QStyle::CQuote => b"\"",
        QStyle::Locale => right_quote,
        _ => b"'",
    };
    // is_shell: C `quoting_style == shell_always_quoting_style` after
    // style resolution — true for both ShellAlways and CQuote? No:
    // CQuote is the literal c_quoting_style, not shell_always.
    let is_shell = style == QStyle::ShellAlways;

    let mut q = QState {
        out: Vec::new(),
        elide,
        style,
        escaping: false,
        pending_shell_escape_end: pending0,
        encountered_single_quote: false,
        all_compat: true,
        unibyte: unibyte_locale(),
        qtt_colon,
    };

    // ---- style-resolution switch ----
    match style {
        QStyle::CQuote => {
            if !elide {
                q.store(b'"');
            }
        }
        QStyle::Locale => {
            if !elide {
                for &b in left_quote {
                    q.store(b);
                }
            }
        }
        QStyle::ShellAlways => {
            if !elide {
                q.store(b'\'');
            }
        }
    }

    let mut i = 0usize;
    while i < n {
        q.escaping = false;
        let mut is_right_quote = false;
        // backslash_escapes && style != shell_always && quote_string_len
        // && memeq(arg+i, quote_string)
        if style != QStyle::ShellAlways
            && !quote_string.is_empty()
            && arg[i..].starts_with(quote_string)
        {
            if elide {
                return Err(());
            }
            is_right_quote = true;
        }

        let c = arg[i];
        let mut compat = false;
        let mut esc: Option<u8> = None;
        let mut mb: Option<(usize, bool)> = None;
        let mut pre: Option<&'static [u8]> = None;

        match c {
            0 => {
                q.start_esc()?;
                if style != QStyle::ShellAlways && i + 1 < n && arg[i + 1].is_ascii_digit() {
                    q.store(b'0');
                    q.store(b'0');
                }
                // c = '0' → store_c stores '0' after the escape prefix
                q.end_esc();
                q.store(b'0');
                if !compat {
                    q.all_compat = false;
                }
                i += 1;
                continue;
            }
            b'?' => {
                // trigraph split only for c_quoting_style with
                // QA_SPLIT_TRIGRAPHS — never set for our callers.
                if is_shell && elide {
                    return Err(());
                }
            }
            0x07 => esc = Some(b'a'),
            0x08 => esc = Some(b'b'),
            0x0c => esc = Some(b'f'),
            b'\n' => {
                if is_shell && elide {
                    return Err(());
                }
                esc = Some(b'n');
            }
            b'\r' => {
                if is_shell && elide {
                    return Err(());
                }
                esc = Some(b'r');
            }
            b'\t' => {
                if is_shell && elide {
                    return Err(());
                }
                esc = Some(b't');
            }
            0x0b => esc = Some(b'v'),
            b'\\' => {
                if is_shell {
                    if elide {
                        return Err(());
                    }
                    // goto store_c: raw backslash
                } else {
                    esc = Some(b'\\');
                }
            }
            b'{' | b'}' => {
                if n == 1 {
                    // isolated → falls into #/~ group → i==0 →
                    // space/special group
                    compat = true;
                    if is_shell && elide {
                        return Err(());
                    }
                }
            }
            b'#' | b'~' => {
                if i == 0 {
                    compat = true;
                    if is_shell && elide {
                        return Err(());
                    }
                }
            }
            b' ' => {
                compat = true;
                if is_shell && elide {
                    return Err(());
                }
            }
            b'!' | b'"' | b'$' | b'&' | b'(' | b')' | b'*' | b';' | b'<' | b'=' | b'>' | b'['
            | b'^' | b'`' | b'|' => {
                if is_shell && elide {
                    return Err(());
                }
            }
            b'\'' => {
                q.encountered_single_quote = true;
                compat = true;
                if is_shell {
                    if elide {
                        return Err(());
                    }
                    pre = Some(b"'\\'");
                    q.pending_shell_escape_end = false;
                }
            }
            b'%'
            | b'+'
            | b','
            | b'-'
            | b'.'
            | b'/'
            | b'0'..=b'9'
            | b'A'..=b'Z'
            | b']'
            | b'_'
            | b'a'..=b'z'
            | b':' => {
                compat = true;
            }
            _ => {
                mb = Some(scan_mb(arg, i, q.unibyte));
            }
        }

        if let Some((m, printable)) = mb {
            compat = printable;
            if 1 < m || (!printable) {
                // multibyte sequence or unprintable unibyte char
                let ilim = i + m;
                let mut j = i;
                let mut cc = arg[j];
                loop {
                    if !printable {
                        q.start_esc()?;
                        q.store(b'0' + (cc >> 6));
                        q.store(b'0' + ((cc >> 3) & 7));
                        cc = b'0' + (cc & 7);
                    } else if is_right_quote {
                        q.store(b'\\');
                        is_right_quote = false;
                    }
                    if ilim <= j + 1 {
                        break;
                    }
                    q.end_esc();
                    q.store(cc);
                    j += 1;
                    cc = arg[j];
                }
                q.end_esc();
                q.store(cc);
                if !compat {
                    q.all_compat = false;
                }
                i = j + 1;
                continue;
            }
        }

        // quote_these_too escape: consulted when
        // ((backslash_escapes && style != shell_always) || elide)
        // && quote_these_too && bit(c).  backslash_escapes and
        // quote_string_len are always true for our styles; only ':'
        // is ever flagged.
        if !is_right_quote && (!is_shell || elide) && q.qtt_colon && c == b':' {
            q.start_esc()?;
            q.end_esc();
            q.store(b':');
            if !compat {
                q.all_compat = false;
            }
            i += 1;
            continue;
        }

        if let Some(p) = pre {
            for &b in p {
                q.store(b);
            }
        }
        if esc.is_some() {
            q.start_esc()?;
        }
        q.end_esc();
        q.store(esc.unwrap_or(c));
        if !compat {
            q.all_compat = false;
        }
        i += 1;
    }

    if q.out.is_empty() && is_shell && elide {
        return Err(());
    }

    // closing quote_string
    if !elide {
        for &b in quote_string {
            q.store(b);
        }
    }
    Ok(QResult {
        out: q.out,
        pending_end: q.pending_shell_escape_end,
        all_compat: q.all_compat,
        encountered_sq: q.encountered_single_quote,
    })
}

/// Non-elide shell_always pass with the C-faithful single-quote
/// handling: a scan pass detects whether every character is compatible
/// with both C and shell quoting; if so the result is restyled to
/// c_quoting_style, otherwise the pass re-runs with
/// pending_shell_escape_end carried over from the scan.
fn quotearg_shell_full(arg: &[u8], qtt_colon: bool) -> Vec<u8> {
    let r = quotearg_pass(arg, false, QStyle::ShellAlways, qtt_colon, false).unwrap_or_default();
    if !r.encountered_sq {
        return r.out;
    }
    if r.all_compat {
        return quotearg_pass(arg, false, QStyle::CQuote, qtt_colon, false)
            .map(|x| x.out)
            .unwrap_or_default();
    }
    quotearg_pass(arg, false, QStyle::ShellAlways, qtt_colon, r.pending_end)
        .map(|x| x.out)
        .unwrap_or_default()
}

/// quotef(): shell-escape quoting with ':' in quote_these_too.
/// Used for file-name diagnostics (coreutils quotef).
pub fn quotef(name: &[u8]) -> Vec<u8> {
    match quotearg_pass(name, true, QStyle::ShellAlways, true, false) {
        Ok(v) => v.out,
        Err(()) => quotearg_shell_full(name, false),
    }
}

/// quoteaf(): shell_escape_always_quoting_style — always '…' quoted,
/// restyled to "…" when a single quote is the only problem.
pub fn quoteaf(name: &[u8]) -> Vec<u8> {
    quotearg_shell_full(name, false)
}

/// quote(): locale_quoting_style — always quoted, C-style escapes.
pub fn quote_locale(name: &[u8]) -> Vec<u8> {
    quotearg_pass(name, false, QStyle::Locale, false, false)
        .map(|x| x.out)
        .unwrap_or_default()
}

static AIX_C_LOCALE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

use std::sync::OnceLock;

// ---------------------------------------------------------------------------
// multibyte string helpers (glibc mbuiter semantics: invalid bytes are
// single characters that match only themselves)
// ---------------------------------------------------------------------------

/// One logical character: byte range plus decoded scalar (None = invalid byte).
#[derive(Clone, Copy, PartialEq)]
pub struct MChar {
    pub start: usize,
    pub end: usize,
    pub cp: Option<u32>,
}

/// Decode like glibc mbrtowc under UTF-8: valid sequences -> scalar;
/// each invalid byte -> a one-byte char with cp=None.
pub fn mb_chars(s: &[u8]) -> Vec<MChar> {
    let mut v = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let b = s[i];
        if b < 0x80 {
            v.push(MChar {
                start: i,
                end: i + 1,
                cp: Some(b as u32),
            });
            i += 1;
            continue;
        }
        let need = if (0xC2..=0xDF).contains(&b) {
            2
        } else if (0xE0..=0xEF).contains(&b) {
            3
        } else if (0xF0..=0xF4).contains(&b) {
            4
        } else {
            0
        };
        let mut cp: u32 = 0;
        let mut ok = need > 0;
        if ok {
            cp = (b as u32) & (0x7F >> need);
            for k in 1..need {
                if i + k >= s.len() || !(0x80..=0xBF).contains(&s[i + k]) {
                    ok = false;
                    break;
                }
                // overlong / surrogate / >U+10FFFF checks
                cp = (cp << 6) | (s[i + k] as u32 & 0x3F);
            }
            if ok {
                let min = match need {
                    2 => 0x80,
                    3 => 0x800,
                    _ => 0x10000,
                };
                if cp < min || (0xD800..=0xDFFF).contains(&cp) || cp > 0x10FFFF {
                    ok = false;
                }
            }
        }
        if ok {
            v.push(MChar {
                start: i,
                end: i + need,
                cp: Some(cp),
            });
            i += need;
        } else {
            v.push(MChar {
                start: i,
                end: i + 1,
                cp: None,
            });
            i += 1;
        }
    }
    v
}

/// mbslen(): number of logical characters.
pub fn mbslen(s: &[u8]) -> usize {
    if !is_utf8_locale() {
        return s.len();
    }
    mb_chars(s).len()
}

/// 1-based logical index of first char in `accept`, or 0.
fn mbs_logical_cspn(s: &[u8], accept: &[u8]) -> usize {
    if accept.is_empty() {
        return 0;
    }
    if !is_utf8_locale() {
        for (i, &b) in s.iter().enumerate() {
            if accept.contains(&b) {
                return i + 1;
            }
        }
        return 0;
    }
    let acc = mb_chars(accept);
    for (idx, c) in mb_chars(s).iter().enumerate() {
        match c.cp {
            Some(cp) => {
                for a in &acc {
                    if a.cp == Some(cp) {
                        return idx + 1;
                    }
                }
            }
            None => {
                if acc
                    .iter()
                    .any(|a| a.cp.is_none() && s[a.start..a.end] == s[c.start..c.end])
                {
                    return idx + 1;
                }
            }
        }
    }
    0
}

/// Logical substring: chars pos..pos+len-1 (1-based); "" if out of range.
fn mbs_logical_substr(s: &[u8], pos: usize, len: usize) -> Vec<u8> {
    if !is_utf8_locale() {
        let llen = s.len();
        if llen < pos || pos == 0 || len == 0 || len == usize::MAX {
            return Vec::new();
        }
        let vlen = len.min(llen - pos + 1);
        return s[pos - 1..pos - 1 + vlen].to_vec();
    }
    let chars = mb_chars(s);
    let llen = chars.len();
    if llen < pos || pos == 0 || len == 0 || len == usize::MAX {
        return Vec::new();
    }
    let vlen = len.min(llen - pos + 1);
    let mut out = Vec::new();
    for c in &chars[pos - 1..pos - 1 + vlen] {
        out.extend_from_slice(&s[c.start..c.end]);
    }
    out
}

// ---------------------------------------------------------------------------
// strcoll approximation (same en_IN multi-level model as SigmaOS-ls)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum CollateMode {
    C,
    Utf8,
}

fn collate_mode() -> CollateMode {
    for var in ["LC_ALL", "LC_COLLATE", "LANG"] {
        if let Ok(v) = std::env::var(var) {
            let v = v.trim();
            if v.is_empty() || v == "C" || v == "POSIX" {
                return CollateMode::C;
            }
            return CollateMode::Utf8;
        }
    }
    CollateMode::C
}

fn strcoll_bytes(a: &[u8], b: &[u8]) -> std::cmp::Ordering {
    if collate_mode() == CollateMode::C {
        return a.cmp(b);
    }
    let sa = String::from_utf8_lossy(a);
    let sb = String::from_utf8_lossy(b);
    let ka: Vec<(u8, u32, u32, u32)> = sa.chars().map(strcoll_key).collect();
    let kb: Vec<(u8, u32, u32, u32)> = sb.chars().map(strcoll_key).collect();
    ka.cmp(&kb).then_with(|| a.cmp(b))
}

// ---------------------------------------------------------------------------
// strintcmp for pure integer strings (-?[0-9]+)
// ---------------------------------------------------------------------------

fn strintcmp(a: &str, b: &str) -> i32 {
    // numcompare() specialised: inputs are "-"? digits+, no decimal point.
    fn norm(s: &str) -> (bool, &str) {
        let (neg, rest) = if let Some(r) = s.strip_prefix('-') {
            (true, r)
        } else {
            (false, s)
        };
        let digits = rest.trim_start_matches('0');
        (neg, if digits.is_empty() { "0" } else { digits })
    }
    let (na, da) = norm(a);
    let (nb, db) = norm(b);
    if na != nb {
        return if na { -1 } else { 1 };
    }
    if da == db {
        return 0;
    }
    let mag = if da.len() != db.len() {
        da.len().cmp(&db.len())
    } else {
        da.cmp(db)
    };
    let mag = match mag {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    };
    if na {
        -mag
    } else {
        mag
    }
}

// ---------------------------------------------------------------------------
// POSIX BRE engine for expr `:` / `match` (RE_SYNTAX_POSIX_BASIC minus
// RE_CONTEXT_INVALID_DUP and RE_NO_EMPTY_RANGES)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum Node {
    Chr(u32), // scalar, or INVALID_BASE+byte for undecodable bytes
    Any,
    Class { neg: bool, items: Vec<CItem> },
    Group(usize, Box<Node>),
    Alt(Vec<Node>),
    Concat(Vec<Node>),
    Rep(Box<Node>, u32, Option<u32>), // min, max(None=inf)
    Bol,
    Eol,
    Backref(usize),
    WordB,
    NotWordB,
    WordStart,
    WordEnd,
    BufStart,
    BufEnd,
}
const INVALID_BASE: u32 = 0x110000;

#[derive(Clone, Debug)]
enum CItem {
    Chr(u32),
    Range(u32, u32),
    Class(u8),
}

// ---- pattern tokenizer -------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum PTok {
    Ch(u32),
    LParen(usize), // group number (1-based, in order of \()
    RParen,
    Star,
    Plus,
    Quest,
    Interval(usize), // index into intervals
    AltOp,           // \|
    Bol,
    Eol,
    Dot,
    LBracket(usize), // index into brackets
    Backref(usize),
    WordOp(u8), // \w \W \s \S \b \B \< \> \` \'
}

type LexOut = (Vec<PTok>, Vec<Vec<u8>>, Vec<(u32, Option<u32>)>);

fn lex_pattern(pat: &[u8]) -> Result<LexOut, &'static str> {
    let chars = mb_chars(pat);
    let n = chars.len();
    let cp_at = |k: usize| {
        chars[k]
            .cp
            .unwrap_or(INVALID_BASE + pat[chars[k].start] as u32)
    };
    let mut toks = Vec::new();
    let mut brackets: Vec<Vec<u8>> = Vec::new();
    let mut intervals: Vec<(u32, Option<u32>)> = Vec::new();
    let mut ngroups = 0usize;
    let mut i = 0usize;
    let mut after_open = true;
    while i < n {
        let c = chars[i].cp;
        let is_bs = c == Some('\\' as u32);
        if is_bs && i + 1 < n {
            let d = cp_at(i + 1);
            let adv = |toks: &mut Vec<PTok>, i: &mut usize, t: PTok, ao: &mut bool| {
                toks.push(t);
                *ao = false;
                *i += 2;
            };
            match d {
                x if x == '(' as u32 => {
                    ngroups += 1;
                    adv(&mut toks, &mut i, PTok::LParen(ngroups), &mut after_open);
                    after_open = true;
                }
                x if x == ')' as u32 => adv(&mut toks, &mut i, PTok::RParen, &mut after_open),
                x if x == '|' as u32 => {
                    adv(&mut toks, &mut i, PTok::AltOp, &mut after_open);
                    after_open = true;
                }
                x if x == '{' as u32 => {
                    // scan for \{n\} \{n,\} \{n,m\}
                    let mut j = i + 2;
                    let mut text = String::new();
                    while j < n {
                        let cj = cp_at(j);
                        if !(cj == ',' as u32 || (cj >= '0' as u32 && cj <= '9' as u32)) {
                            break;
                        }
                        text.push(cj as u8 as char);
                        j += 1;
                    }
                    let closed =
                        j + 1 < n && chars[j].cp == Some('\\' as u32) && cp_at(j + 1) == '}' as u32;
                    let parts: Vec<&str> = text.split(',').collect();
                    let valid = closed
                        && j > i + 2
                        && parts.len() <= 2
                        && parts
                            .iter()
                            .all(|p| p.is_empty() || p.chars().all(|c| c.is_ascii_digit()))
                        && !(parts.len() == 2 && parts[0].is_empty() && parts[1].is_empty());
                    if valid {
                        let lo: u32 = parts[0].parse().unwrap_or(u32::MAX);
                        let hi = if parts.len() == 1 {
                            Some(lo)
                        } else if parts[1].is_empty() {
                            None
                        } else {
                            Some(parts[1].parse().unwrap_or(u32::MAX))
                        };
                        intervals.push((lo, hi));
                        toks.push(PTok::Interval(intervals.len() - 1));
                        after_open = false;
                        i = j + 2;
                        continue;
                    } else {
                        toks.push(PTok::Ch('{' as u32));
                        after_open = false;
                        i += 2;
                    }
                    continue;
                }
                x if (x >= '1' as u32 && x <= '9' as u32) => adv(
                    &mut toks,
                    &mut i,
                    PTok::Backref((x - '0' as u32) as usize),
                    &mut after_open,
                ),
                x if x == '+' as u32 => adv(&mut toks, &mut i, PTok::Plus, &mut after_open),
                x if x == '?' as u32 => adv(&mut toks, &mut i, PTok::Quest, &mut after_open),
                x if x == 'w' as u32 => adv(&mut toks, &mut i, PTok::WordOp(0), &mut after_open),
                x if x == 'W' as u32 => adv(&mut toks, &mut i, PTok::WordOp(1), &mut after_open),
                x if x == 's' as u32 => adv(&mut toks, &mut i, PTok::WordOp(2), &mut after_open),
                x if x == 'S' as u32 => adv(&mut toks, &mut i, PTok::WordOp(3), &mut after_open),
                x if x == 'b' as u32 => adv(&mut toks, &mut i, PTok::WordOp(4), &mut after_open),
                x if x == 'B' as u32 => adv(&mut toks, &mut i, PTok::WordOp(5), &mut after_open),
                x if x == '<' as u32 => adv(&mut toks, &mut i, PTok::WordOp(6), &mut after_open),
                x if x == '>' as u32 => adv(&mut toks, &mut i, PTok::WordOp(7), &mut after_open),
                x if x == '`' as u32 => adv(&mut toks, &mut i, PTok::WordOp(8), &mut after_open),
                x if x == '\'' as u32 => adv(&mut toks, &mut i, PTok::WordOp(9), &mut after_open),
                _ => {
                    // escaped ordinary char = literal (may be multibyte)
                    toks.push(PTok::Ch(d));
                    after_open = false;
                    i += 2;
                }
            }
            continue;
        }
        if is_bs {
            // trailing backslash: literal backslash
            toks.push(PTok::Ch('\\' as u32));
            after_open = false;
            i += 1;
            continue;
        }
        let cu = c.unwrap_or(INVALID_BASE + pat[chars[i].start] as u32);
        match cu {
            x if x == '.' as u32 => {
                toks.push(PTok::Dot);
                after_open = false;
                i += 1;
            }
            x if x == '*' as u32 => {
                if after_open {
                    toks.push(PTok::Ch('*' as u32));
                } else {
                    toks.push(PTok::Star);
                }
                after_open = false;
                i += 1;
            }
            x if x == '^' as u32 => {
                if after_open {
                    toks.push(PTok::Bol);
                } else {
                    toks.push(PTok::Ch('^' as u32));
                }
                after_open = false;
                i += 1;
            }
            x if x == '$' as u32 => {
                let is_end = i + 1 == n
                    || (i + 2 < n
                        && chars[i + 1].cp == Some('\\' as u32)
                        && cp_at(i + 2) == ')' as u32);
                if is_end {
                    toks.push(PTok::Eol);
                } else {
                    toks.push(PTok::Ch('$' as u32));
                }
                after_open = false;
                i += 1;
            }
            x if x == '[' as u32 => {
                let start = i;
                let mut j = i + 1;
                if j < n && cp_at(j) == '^' as u32 {
                    j += 1;
                }
                if j < n && cp_at(j) == ']' as u32 {
                    j += 1;
                }
                let mut closed = false;
                while j < n {
                    if cp_at(j) == ']' as u32 {
                        closed = true;
                        j += 1;
                        break;
                    }
                    if cp_at(j) == '[' as u32 && j + 1 < n {
                        let d = cp_at(j + 1);
                        if d == ':' as u32 || d == '.' as u32 || d == '=' as u32 {
                            let (o, cl) = match d {
                                x if x == ':' as u32 => (':', ":]"),
                                x if x == '.' as u32 => ('.', ".]"),
                                _ => ('=', "=]"),
                            };
                            let _ = o;
                            let mut k = j + 2;
                            let mut found = false;
                            while k + 1 < n {
                                if chars[k].cp == Some(cl.as_bytes()[0] as u32)
                                    && chars[k + 1].cp == Some(cl.as_bytes()[1] as u32)
                                {
                                    found = true;
                                    k += 2;
                                    break;
                                }
                                k += 1;
                            }
                            if !found {
                                return Err("Unmatched [ or [^");
                            }
                            j = k;
                            continue;
                        }
                    }
                    j += 1;
                }
                if !closed {
                    return Err("Unmatched [ or [^");
                }
                let end_byte = chars[j - 1].end;
                brackets.push(pat[chars[start].start..end_byte].to_vec());
                toks.push(PTok::LBracket(brackets.len() - 1));
                after_open = false;
                i = j;
            }
            _ => {
                toks.push(PTok::Ch(cu));
                after_open = false;
                i += 1;
            }
        }
    }
    Ok((toks, brackets, intervals))
}

// ---- parser: tokens -> Node tree ----------------------------------------

struct P<'a> {
    toks: &'a [PTok],
    brackets: &'a [Vec<u8>],
    intervals: &'a [(u32, Option<u32>)],
    pos: usize,
}

impl<'a> P<'a> {
    fn peek(&self) -> Option<PTok> {
        self.toks.get(self.pos).copied()
    }
    fn next(&mut self) -> Option<PTok> {
        let t = self.peek();
        if t.is_some() {
            self.pos += 1;
        }
        t
    }

    fn parse_alt(&mut self) -> Result<Node, &'static str> {
        let mut branches = vec![self.parse_cat()?];
        while self.peek() == Some(PTok::AltOp) {
            self.next();
            branches.push(self.parse_cat()?);
        }
        if branches.len() == 1 {
            Ok(branches.pop().unwrap())
        } else {
            Ok(Node::Alt(branches))
        }
    }

    fn parse_cat(&mut self) -> Result<Node, &'static str> {
        let mut nodes = Vec::new();
        while let Some(t) = self.peek() {
            if matches!(t, PTok::RParen | PTok::AltOp) {
                break;
            }
            nodes.push(self.parse_rep()?);
        }
        if nodes.len() == 1 {
            Ok(nodes.pop().unwrap())
        } else {
            Ok(Node::Concat(nodes))
        }
    }

    fn parse_rep(&mut self) -> Result<Node, &'static str> {
        let mut atom = self.parse_atom()?;
        loop {
            let (mn, mx) = match self.peek() {
                Some(PTok::Star) => {
                    self.next();
                    (0, None)
                }
                Some(PTok::Plus) => {
                    self.next();
                    (1, None)
                }
                Some(PTok::Quest) => {
                    self.next();
                    (0, Some(1))
                }
                Some(PTok::Interval(k)) => {
                    self.next();
                    let (lo, hi) = self.intervals[k];
                    (lo, hi)
                }
                _ => break,
            };
            atom = Node::Rep(Box::new(atom), mn, mx);
        }
        Ok(atom)
    }

    fn parse_atom(&mut self) -> Result<Node, &'static str> {
        match self.next() {
            Some(PTok::Ch(c)) => Ok(Node::Chr(c)),
            Some(PTok::Dot) => Ok(Node::Any),
            Some(PTok::Bol) => Ok(Node::Bol),
            Some(PTok::Eol) => Ok(Node::Eol),
            Some(PTok::LParen(g)) => {
                let inner = self.parse_alt()?;
                if self.next() != Some(PTok::RParen) {
                    return Err("Unmatched ( or \\(");
                }
                Ok(Node::Group(g, Box::new(inner)))
            }
            Some(PTok::RParen) => Err("Unmatched ) or \\)"),
            Some(PTok::AltOp) => Err("Invalid preceding regular expression"),
            Some(PTok::Backref(n)) => {
                if n > 9 {
                    return Err("Invalid back reference");
                }
                Ok(Node::Backref(n))
            }
            Some(PTok::WordOp(k)) => Ok(match k {
                0 => Node::Class {
                    neg: false,
                    items: vec![CItem::Class(12)],
                },
                1 => Node::Class {
                    neg: true,
                    items: vec![CItem::Class(12)],
                },
                2 => Node::Class {
                    neg: false,
                    items: vec![CItem::Class(9)],
                },
                3 => Node::Class {
                    neg: true,
                    items: vec![CItem::Class(9)],
                },
                4 => Node::WordB,
                5 => Node::NotWordB,
                6 => Node::WordStart,
                7 => Node::WordEnd,
                8 => Node::BufStart,
                9 => Node::BufEnd,
                _ => unreachable!(),
            }),
            Some(PTok::LBracket(k)) => {
                let (neg, items) = compile_bracket(&self.brackets[k])?;
                Ok(Node::Class { neg, items })
            }
            Some(PTok::Star)
            | Some(PTok::Plus)
            | Some(PTok::Quest)
            | Some(PTok::Interval(_))
            | None => Err("Invalid preceding regular expression"),
        }
    }
}

// ---- bracket expression compiler ---------------------------------------

fn class_id(name: &str) -> Option<u8> {
    Some(match name {
        "alnum" => 0,
        "alpha" => 1,
        "blank" => 2,
        "cntrl" => 3,
        "digit" => 4,
        "graph" => 5,
        "lower" => 6,
        "print" => 7,
        "punct" => 8,
        "space" => 9,
        "upper" => 10,
        "xdigit" => 11,
        _ => return None,
    })
}

fn compile_bracket(raw: &[u8]) -> Result<(bool, Vec<CItem>), &'static str> {
    let chars = mb_chars(raw);
    let n = chars.len();
    let mut idx = 1;
    let mut neg = false;
    if idx < n && chars[idx].cp == Some('^' as u32) {
        neg = true;
        idx += 1;
    }
    let mut items: Vec<CItem> = Vec::new();
    let mut first = true;
    while idx < n {
        let c = chars[idx];
        if c.cp == Some(']' as u32) && !first {
            return Ok((neg, items));
        }
        first = false;
        if c.cp == Some('[' as u32) && idx + 1 < n {
            let d = chars[idx + 1].cp;
            if d == Some(':' as u32) || d == Some('.' as u32) || d == Some('=' as u32) {
                let kind = d.unwrap();
                let mut j = idx + 2;
                let mut content: Vec<MChar> = Vec::new();
                let mut closed = false;
                while j + 1 < n {
                    if chars[j].cp == Some(kind) && chars[j + 1].cp == Some(']' as u32) {
                        closed = true;
                        break;
                    }
                    content.push(chars[j]);
                    j += 1;
                }
                if !closed {
                    return Err("Unmatched [ or [^");
                }
                if kind == ':' as u32 {
                    let b0 = content[0].start;
                    let b1 = content[content.len() - 1].end;
                    let name = String::from_utf8_lossy(&raw[b0..b1]).into_owned();
                    match class_id(&name) {
                        Some(id) => items.push(CItem::Class(id)),
                        None => return Err("Invalid character class name"),
                    }
                } else {
                    for m in &content {
                        items.push(CItem::Chr(
                            m.cp.unwrap_or(INVALID_BASE + raw[m.start] as u32),
                        ));
                    }
                }
                idx = j + 2;
                continue;
            }
        }
        let lo = c.cp.unwrap_or(INVALID_BASE + raw[c.start] as u32);
        if idx + 2 < n
            && chars[idx + 1].cp == Some('-' as u32)
            && chars[idx + 2].cp != Some(']' as u32)
        {
            let hi = chars[idx + 2]
                .cp
                .unwrap_or(INVALID_BASE + raw[chars[idx + 2].start] as u32);
            if lo <= hi {
                items.push(CItem::Range(lo, hi));
            } else {
                items.push(CItem::Chr(lo));
                items.push(CItem::Chr('-' as u32));
                items.push(CItem::Chr(hi));
            }
            idx += 3;
            continue;
        }
        items.push(CItem::Chr(lo));
        idx += 1;
    }
    Err("Unmatched [ or [^")
}

fn is_word_cp(cp: Option<u32>) -> bool {
    match cp {
        Some(c) => c < INVALID_BASE && class_member(12, c),
        None => false,
    }
}

// ---- matcher: exhaustive POSIX leftmost-longest DFS ----------------------

type Caps = Vec<Option<(usize, usize)>>;

struct Matcher<'a> {
    s: &'a [MChar],
    raw: &'a [u8],
    caps: Caps, // char-index spans, 1..=9 used
    best: Option<(usize, Caps)>,
    budget: usize,
}

fn chr_eq(node_cp: u32, m: &MChar, raw: &[u8]) -> bool {
    if node_cp >= INVALID_BASE {
        m.cp.is_none() && raw[m.start] as u32 == node_cp - INVALID_BASE
    } else {
        m.cp == Some(node_cp)
    }
}

/// strcoll key: (section, basepos, case, variant).  glibc orders by
/// base letter first (case-insensitive primary), then case, then variant.
fn strcoll_key(c: char) -> (u8, u32, u32, u32) {
    let extra = |cp: u32| -> Option<u32> {
        match cp {
            0xDF | 0x1E9E => Some('s' as u32),
            0xE6 | 0xC6 => Some('a' as u32),
            0xF8 | 0xD8 | 0x153 | 0x152 => Some('o' as u32),
            0xF0 | 0xD0 | 0x111 | 0x110 => Some('d' as u32),
            0xFE | 0xDE => Some('t' as u32),
            0x142 | 0x141 => Some('l' as u32),
            0x131 => Some('i' as u32),
            _ => None,
        }
    };
    let basepos = |b: u32| -> u32 {
        if (65..=90).contains(&b) {
            b - 65
        } else if (97..=122).contains(&b) {
            b - 97
        } else {
            26 + (b % 251)
        }
    };
    match c {
        '$' => (0, 0, 0, 0),
        '0'..='9' => (1, c as u32 - '0' as u32, 0, 0),
        'a'..='z' => (2, c as u32 - 'a' as u32, 0, 0),
        'A'..='Z' => (2, c as u32 - 'A' as u32, 1, 0),
        _ => {
            if let Some(d) = c.to_digit(10) {
                return (1, d, 0, 0);
            }
            if c.is_alphabetic() {
                let base = base_letter(c as u32).or_else(|| extra(c as u32));
                match base {
                    Some(b) => (
                        2,
                        basepos(b),
                        if c.is_uppercase() { 1 } else { 0 },
                        c as u32,
                    ),
                    None => (3, c as u32, 0, 0),
                }
            } else if !c.is_ascii() {
                (4, c as u32, 0, 0)
            } else {
                (0, c as u32, 0, 0)
            }
        }
    }
}

/// bracket-range key: lowercase block (with variants interleaved) sorts
/// before the uppercase block — matching glibc regcomp range semantics.
fn range_key(c: char) -> (u8, u32, u32) {
    let extra = |cp: u32| -> Option<u32> {
        match cp {
            0xDF | 0x1E9E => Some('s' as u32),
            0xE6 | 0xC6 => Some('a' as u32),
            0xF8 | 0xD8 | 0x153 | 0x152 => Some('o' as u32),
            0xF0 | 0xD0 | 0x111 | 0x110 => Some('d' as u32),
            0xFE | 0xDE => Some('t' as u32),
            0x142 | 0x141 => Some('l' as u32),
            0x131 => Some('i' as u32),
            _ => None,
        }
    };
    let basepos = |b: u32| -> u32 {
        if (65..=90).contains(&b) {
            b - 65
        } else if (97..=122).contains(&b) {
            b - 97
        } else {
            26 + (b % 251)
        }
    };
    match c {
        '$' => (0, 0, 0),
        '0'..='9' => (1, c as u32 - '0' as u32, 0),
        'a'..='z' => (2, c as u32 - 'a' as u32, 0),
        'A'..='Z' => (3, c as u32 - 'A' as u32, 0),
        _ => {
            if let Some(d) = c.to_digit(10) {
                return (1, d, 0);
            }
            if c.is_alphabetic() {
                let base = base_letter(c as u32).or_else(|| extra(c as u32));
                match base {
                    Some(b) if !c.is_uppercase() => (2, basepos(b), c as u32),
                    Some(b) => (3, basepos(b), c as u32),
                    None => (4, c as u32, 0),
                }
            } else if !c.is_ascii() {
                (5, c as u32, 0)
            } else {
                (0, c as u32, 0)
            }
        }
    }
}

fn range_hit(lo: u32, hi: u32, cp: Option<u32>, raw_byte: u8) -> bool {
    if lo >= INVALID_BASE || hi >= INVALID_BASE {
        return match cp {
            Some(c) => c >= lo && c <= hi,
            None => raw_byte as u32 >= lo && raw_byte as u32 <= hi,
        };
    }
    let (Some(lc), Some(hc)) = (char::from_u32(lo), char::from_u32(hi)) else {
        return false;
    };
    let lk = range_key(lc);
    let hk = range_key(hc);
    match cp.and_then(char::from_u32) {
        Some(cc) => {
            let ck = range_key(cc);
            lk <= ck && ck <= hk
        }
        None => {
            // invalid byte: only matches invalid-byte endpoints
            lo >= INVALID_BASE
                && hi >= INVALID_BASE
                && raw_byte as u32 >= lo - INVALID_BASE
                && raw_byte as u32 <= hi - INVALID_BASE
        }
    }
}

fn class_hit(items: &[CItem], cp: Option<u32>, raw_byte: u8) -> bool {
    match cp {
        Some(c) => items.iter().any(|it| match it {
            CItem::Chr(x) => *x == c,
            CItem::Range(a, b) => range_hit(*a, *b, Some(c), raw_byte),
            CItem::Class(id) => class_member(*id, c),
        }),
        None => items.iter().any(|it| match it {
            CItem::Chr(x) => *x >= INVALID_BASE && *x - INVALID_BASE == raw_byte as u32,
            _ => false,
        }),
    }
}

fn is_boundary_word(m: &Matcher, pos: usize) -> bool {
    let before = pos > 0 && is_word_cp(m.s[pos - 1].cp);
    let after = pos < m.s.len() && is_word_cp(m.s[pos].cp);
    before != after
}

fn run_node(m: &mut Matcher, node: &Node, pos: usize, k: &mut dyn FnMut(&mut Matcher, usize)) {
    if m.budget == 0 {
        return;
    }
    m.budget -= 1;
    match node {
        Node::Chr(c) => {
            if pos < m.s.len() && chr_eq(*c, &m.s[pos], m.raw) {
                k(m, pos + 1);
            }
        }
        Node::Any => {
            if pos < m.s.len() {
                k(m, pos + 1);
            }
        }
        Node::Class { neg, items } => {
            if pos < m.s.len() {
                let hit = class_hit(items, m.s[pos].cp, m.raw[m.s[pos].start]);
                if hit != *neg {
                    k(m, pos + 1);
                }
            }
        }
        Node::Bol => {
            if pos == 0 {
                k(m, pos);
            }
        }
        Node::Eol => {
            if pos == m.s.len() {
                k(m, pos);
            }
        }
        Node::BufStart => {
            if pos == 0 {
                k(m, pos);
            }
        }
        Node::BufEnd => {
            if pos == m.s.len() {
                k(m, pos);
            }
        }
        Node::WordB => {
            if is_boundary_word(m, pos) {
                k(m, pos);
            }
        }
        Node::NotWordB => {
            if !is_boundary_word(m, pos) {
                k(m, pos);
            }
        }
        Node::WordStart => {
            let w = pos < m.s.len() && is_word_cp(m.s[pos].cp);
            let b = pos > 0 && is_word_cp(m.s[pos - 1].cp);
            if w && !b {
                k(m, pos);
            }
        }
        Node::WordEnd => {
            let w = pos > 0 && is_word_cp(m.s[pos - 1].cp);
            let a = pos < m.s.len() && is_word_cp(m.s[pos].cp);
            if w && !a {
                k(m, pos);
            }
        }
        Node::Backref(g) => {
            if let Some(Some((a, b))) = m.caps.get(*g) {
                let len = b - a;
                if pos + len <= m.s.len()
                    && (0..len).all(|i| {
                        let x = &m.s[a + i];
                        let y = &m.s[pos + i];
                        x.cp == y.cp && (x.cp.is_some() || m.raw[x.start] == m.raw[y.start])
                    })
                {
                    k(m, pos + len);
                }
            }
        }
        Node::Group(g, inner) => {
            let g = *g;
            let saved = m.caps[g];
            run_node(m, inner, pos, &mut |m2, p2| {
                let old = m2.caps[g];
                m2.caps[g] = Some((pos, p2));
                k(m2, p2);
                m2.caps[g] = old;
            });
            m.caps[g] = saved;
        }
        Node::Concat(ns) => run_seq(m, ns, 0, pos, k),
        Node::Alt(bs) => {
            for b in bs {
                run_node(m, b, pos, k);
            }
        }
        Node::Rep(inner, mn, mx) => {
            rep(m, inner, *mn, *mx, 0, pos, k);
        }
    }
}

fn rep(
    m: &mut Matcher,
    inner: &Node,
    mn: u32,
    mx: Option<u32>,
    count: u32,
    pos: usize,
    k: &mut dyn FnMut(&mut Matcher, usize),
) {
    // try to match `inner` once more (greedy: prefer more reps),
    // then continue; also allow stopping when count >= mn.
    let can_more = mx.map_or(true, |x| count < x);
    if can_more && m.budget > 0 {
        let mut progressed = false;
        run_node(m, inner, pos, &mut |m2, p2| {
            // empty iteration guard
            if p2 == pos {
                return;
            }
            progressed = true;
            rep(m2, inner, mn, mx, count + 1, p2, k);
        });
        let _ = progressed;
    }
    if count >= mn {
        k(m, pos);
    }
}

fn run_seq(
    m: &mut Matcher,
    ns: &[Node],
    i: usize,
    pos: usize,
    k: &mut dyn FnMut(&mut Matcher, usize),
) {
    if i == ns.len() {
        k(m, pos);
        return;
    }
    run_node(m, &ns[i], pos, &mut |m2, p2| run_seq(m2, ns, i + 1, p2, k));
}

/// POSIX leftmost-longest: explore all paths, keep longest end;
/// ties keep first-found (greedy DFS order approximates submatch rules).
fn regex_match(pat: &[u8], s: &[u8]) -> Result<Option<(usize, Caps)>, &'static str> {
    let (toks, brackets, intervals) = lex_pattern(pat)?;
    let mut p = P {
        toks: &toks,
        brackets: &brackets,
        intervals: &intervals,
        pos: 0,
    };
    let root = p.parse_alt()?;
    if p.pos != toks.len() {
        return Err("Unmatched ) or \\)");
    }
    let chars = mb_chars(s);
    let ngroups = toks
        .iter()
        .filter_map(|t| match t {
            PTok::LParen(g) => Some(*g),
            _ => None,
        })
        .max()
        .unwrap_or(0);
    let mut m = Matcher {
        s: &chars,
        raw: s,
        caps: vec![None; ngroups + 1],
        best: None,
        budget: 4_000_000,
    };
    run_node(&mut m, &root, 0, &mut |m2, end| {
        let better = match &m2.best {
            None => true,
            Some((be, _)) => end > *be,
        };
        if better {
            m2.best = Some((end, m2.caps.clone()));
        }
    });
    Ok(m.best)
}

// ---- value type + expr evaluator ----------------------------------------

use num_bigint::BigInt;
use num_bigint::Sign;
use num_traits::Zero;
use std::cmp::Ordering;

#[derive(Clone, Debug)]
enum Val {
    Int(BigInt),
    Str(Vec<u8>),
}

impl Val {
    fn is_null(&self) -> bool {
        match self {
            Val::Int(i) => i.is_zero(),
            Val::Str(s) => {
                if s.is_empty() {
                    return true;
                }
                let mut i = usize::from(s[0] == b'-');
                loop {
                    let b = if i < s.len() { s[i] } else { 0 };
                    if b != b'0' {
                        return false;
                    }
                    i += 1;
                    if i >= s.len() {
                        break;
                    }
                }
                true
            }
        }
    }
}

fn looks_like_integer(s: &[u8]) -> bool {
    let mut i = usize::from(s.first() == Some(&b'-'));
    if i >= s.len() {
        return false;
    }
    while i < s.len() {
        if !s[i].is_ascii_digit() {
            return false;
        }
        i += 1;
    }
    true
}

fn tostring(v: &mut Val) {
    if let Val::Int(i) = v {
        *v = Val::Str(i.to_string().into_bytes());
    }
}

fn toarith(v: &mut Val) -> bool {
    match v {
        Val::Int(_) => true,
        Val::Str(s) => {
            if !looks_like_integer(s) {
                return false;
            }
            let txt = String::from_utf8_lossy(s).into_owned();
            match txt.parse::<BigInt>() {
                Ok(i) => {
                    *v = Val::Int(i);
                    true
                }
                Err(_) => {
                    *v = Val::Int(BigInt::zero());
                    true
                }
            }
        }
    }
}

fn getsize(i: &BigInt) -> usize {
    if i.sign() == Sign::Minus {
        return usize::MAX;
    }
    if let Some(u) = i.to_usize() {
        if u < usize::MAX {
            return u;
        }
    }
    usize::MAX - 1
}

use num_traits::ToPrimitive;

struct Args<'a> {
    a: &'a [String],
    i: usize,
}

impl<'a> Args<'a> {
    fn peek(&self) -> Option<&'a str> {
        self.a.get(self.i).map(|s| s.as_str())
    }
    fn nextarg(&mut self, s: &str) -> bool {
        if self.peek() == Some(s) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn nomore(&self) -> bool {
        self.i >= self.a.len()
    }
    fn prev(&self) -> &'a str {
        &self.a[self.i - 1]
    }
}

fn eval(args: &mut Args, evaluate: bool) -> Result<Val, String> {
    let mut l = eval1(args, evaluate)?;
    while args.nextarg("|") {
        let r = eval1(args, evaluate && l.is_null())?;
        if l.is_null() {
            l = r;
            if l.is_null() {
                l = Val::Int(BigInt::zero());
            }
        }
    }
    Ok(l)
}

fn eval1(args: &mut Args, ev: bool) -> Result<Val, String> {
    let mut l = eval2(args, ev)?;
    while args.nextarg("&") {
        let r = eval2(args, ev && !l.is_null())?;
        if l.is_null() || r.is_null() {
            l = Val::Int(BigInt::zero());
        }
    }
    Ok(l)
}

fn eval2(args: &mut Args, ev: bool) -> Result<Val, String> {
    let mut l = eval3(args, ev)?;
    loop {
        let fxn = if args.nextarg("<") {
            0
        } else if args.nextarg("<=") {
            1
        } else if args.nextarg("=") || args.nextarg("==") {
            2
        } else if args.nextarg("!=") {
            3
        } else if args.nextarg(">=") {
            4
        } else if args.nextarg(">") {
            5
        } else {
            break;
        };
        let mut r = eval3(args, ev)?;
        if ev {
            tostring(&mut l);
            tostring(&mut r);
            let (ls, rs) = match (&l, &r) {
                (Val::Str(a), Val::Str(b)) => (a.clone(), b.clone()),
                _ => unreachable!(),
            };
            let cmp = if looks_like_integer(&ls) && looks_like_integer(&rs) {
                let sa = String::from_utf8_lossy(&ls);
                let sb = String::from_utf8_lossy(&rs);
                strintcmp(&sa, &sb)
            } else {
                match strcoll_bytes(&ls, &rs) {
                    Ordering::Less => -1,
                    Ordering::Equal => 0,
                    Ordering::Greater => 1,
                }
            };
            let val = match fxn {
                0 => cmp < 0,
                1 => cmp <= 0,
                2 => cmp == 0,
                3 => cmp != 0,
                4 => cmp >= 0,
                _ => cmp > 0,
            };
            l = Val::Int(BigInt::from(val as i32));
        }
        let _ = r;
    }
    Ok(l)
}

fn eval3(args: &mut Args, ev: bool) -> Result<Val, String> {
    let mut l = eval4(args, ev)?;
    loop {
        let plus = if args.nextarg("+") {
            true
        } else if args.nextarg("-") {
            false
        } else {
            break;
        };
        let mut r = eval4(args, ev)?;
        if ev {
            if !toarith(&mut l) || !toarith(&mut r) {
                return Err("non-integer argument".into());
            }
            if let (Val::Int(a), Val::Int(b)) = (&mut l, &mut r) {
                if plus {
                    *a += b.clone();
                } else {
                    *a -= b.clone();
                }
            }
        }
    }
    Ok(l)
}

fn eval4(args: &mut Args, ev: bool) -> Result<Val, String> {
    let mut l = eval5(args, ev)?;
    loop {
        let fxn = if args.nextarg("*") {
            0
        } else if args.nextarg("/") {
            1
        } else if args.nextarg("%") {
            2
        } else {
            break;
        };
        let mut r = eval5(args, ev)?;
        if ev {
            if !toarith(&mut l) || !toarith(&mut r) {
                return Err("non-integer argument".into());
            }
            if fxn != 0 {
                if let Val::Int(b) = &r {
                    if b.is_zero() {
                        return Err("division by zero".into());
                    }
                }
            }
            if let (Val::Int(a), Val::Int(b)) = (&mut l, &r) {
                *a = match fxn {
                    0 => a.clone() * b.clone(),
                    1 => a.clone() / b.clone(),
                    _ => a.clone() % b.clone(),
                };
            }
        }
    }
    Ok(l)
}

fn eval5(args: &mut Args, ev: bool) -> Result<Val, String> {
    let mut l = eval6(args, ev)?;
    while args.nextarg(":") {
        let r = eval6(args, ev)?;
        if ev {
            l = docolon(l, r)?;
        }
    }
    Ok(l)
}

fn docolon(sv: Val, pv: Val) -> Result<Val, String> {
    let mut sv = sv;
    let mut pv = pv;
    tostring(&mut sv);
    tostring(&mut pv);
    let (s, p) = match (&sv, &pv) {
        (Val::Str(a), Val::Str(b)) => (a.clone(), b.clone()),
        _ => unreachable!(),
    };
    match regex_match(&p, &s) {
        Err(e) => Err(e.to_string()),
        Ok(None) => {
            // distinguish group vs no-group for null type
            let has_groups = lex_pattern(&p)
                .map(|(t, _, _)| t.iter().any(|x| matches!(x, PTok::LParen(_))))
                .unwrap_or(false);
            Ok(if has_groups {
                Val::Str(Vec::new())
            } else {
                Val::Int(BigInt::zero())
            })
        }
        Ok(Some((end_chars, caps))) => {
            let has_groups = caps.iter().skip(1).any(|c| c.is_some())
                || lex_pattern(&p)
                    .map(|(t, _, _)| t.iter().any(|x| matches!(x, PTok::LParen(_))))
                    .unwrap_or(false);
            if has_groups {
                // group 1 span
                match caps.get(1).copied().flatten() {
                    Some((a, b)) if b > a || a == b => {
                        // byte span of chars a..b
                        let chars = mb_chars(&s);
                        let bs = if a == b {
                            chars.get(a).map(|c| c.start).unwrap_or(s.len())
                        } else {
                            chars[a].start
                        };
                        let be = if a == b { bs } else { chars[b - 1].end };
                        Ok(Val::Str(s[bs..be].to_vec()))
                    }
                    _ => Ok(Val::Str(Vec::new())),
                }
            } else {
                Ok(Val::Int(BigInt::from(end_chars as u64)))
            }
        }
    }
}

fn eval6(args: &mut Args, ev: bool) -> Result<Val, String> {
    if args.nextarg("+") {
        if args.nomore() {
            return Err(format!("syntax error: missing argument after {}", q("+")));
        }
        let s = args.a[args.i].clone();
        args.i += 1;
        return Ok(Val::Str(s.into_bytes()));
    }
    if args.nextarg("length") {
        let mut r = eval6(args, ev)?;
        tostring(&mut r);
        if let Val::Str(s) = &r {
            return Ok(Val::Int(BigInt::from(mbslen(s) as u64)));
        }
        unreachable!()
    }
    if args.nextarg("match") {
        let l = eval6(args, ev)?;
        let r = eval6(args, ev)?;
        if ev {
            return docolon(l, r);
        }
        return Ok(l);
    }
    if args.nextarg("index") {
        let mut l = eval6(args, ev)?;
        let mut r = eval6(args, ev)?;
        tostring(&mut l);
        tostring(&mut r);
        if let (Val::Str(a), Val::Str(b)) = (&l, &r) {
            return Ok(Val::Int(BigInt::from(mbs_logical_cspn_pub(a, b) as u64)));
        }
        unreachable!()
    }
    if args.nextarg("substr") {
        let mut l = eval6(args, ev)?;
        let mut i1 = eval6(args, ev)?;
        let mut i2 = eval6(args, ev)?;
        tostring(&mut l);
        let ok = toarith(&mut i1) && toarith(&mut i2);
        if !ok {
            return Ok(Val::Str(Vec::new()));
        }
        if let (Val::Str(s), Val::Int(p), Val::Int(le)) = (&l, &i1, &i2) {
            let pos = getsize(p);
            let len = getsize(le);
            let sub = mbs_logical_substr_pub(s, pos, len);
            return Ok(Val::Str(sub));
        }
        unreachable!()
    }
    eval7(args, ev)
}

fn mbs_logical_cspn_pub(s: &[u8], accept: &[u8]) -> usize {
    mbs_logical_cspn(s, accept)
}
fn mbs_logical_substr_pub(s: &[u8], pos: usize, len: usize) -> Vec<u8> {
    mbs_logical_substr(s, pos, len)
}

fn q(s: &str) -> String {
    String::from_utf8_lossy(&quote_locale(s.as_bytes())).into_owned()
}

fn eval7(args: &mut Args, ev: bool) -> Result<Val, String> {
    if args.nomore() {
        let prev = args
            .a
            .get(args.i.wrapping_sub(1))
            .cloned()
            .unwrap_or_default();
        return Err(format!("syntax error: missing argument after {}", q(&prev)));
    }
    if args.nextarg("(") {
        let v = eval(args, ev)?;
        if args.nomore() {
            return Err(format!(
                "syntax error: expecting ')' after {}",
                q(args.prev())
            ));
        }
        if !args.nextarg(")") {
            return Err(format!(
                "syntax error: expecting ')' instead of {}",
                q(args.peek().unwrap())
            ));
        }
        return Ok(v);
    }
    if args.nextarg(")") {
        return Err("syntax error: unexpected ')'".into());
    }
    let s = args.a[args.i].clone();
    args.i += 1;
    Ok(Val::Str(s.into_bytes()))
}

/// Run expr on argv (without program name). Returns exit code.
pub fn expr_main_pub(argv: &[String]) -> i32 {
    expr_main(argv)
}
fn expr_main(argv: &[String]) -> i32 {
    if argv.is_empty() {
        eprintln!(
            "{}: missing operand",
            std::env::args().next().unwrap_or_else(|| "expr".into())
        );
        eprintln!("Try 'expr --help' for more information.");
        return 2;
    }
    let mut args = Args { a: argv, i: 0 };
    let res = eval(&mut args, true).and_then(|v| {
        if args.nomore() {
            Ok(v)
        } else {
            Err(format!(
                "syntax error: unexpected argument {}",
                q(args.peek().unwrap())
            ))
        }
    });
    match res {
        Err(e) => {
            // GNU prints "expr: <msg>" — msg may contain quoted strings
            if e.starts_with("syntax error") {
                eprintln!(
                    "{}: {}",
                    std::env::args().next().unwrap_or_else(|| "expr".into()),
                    e
                );
            } else {
                eprintln!(
                    "{}: {}",
                    std::env::args().next().unwrap_or_else(|| "expr".into()),
                    e
                );
            }
            2
        }
        Ok(v) => {
            let nul = v.is_null();
            match &v {
                Val::Int(i) => println!("{}", i),
                Val::Str(s) => println!("{}", String::from_utf8_lossy(s)),
            }
            if nul {
                1
            } else {
                0
            }
        }
    }
}

/// Whether LC_MESSAGES resolves to an English locale. GNU suppresses
/// the --help "Report any translation bugs" line for en_* locales only.
/// Uses `locale` so invalid locale names fall back to "C" exactly like
/// setlocale(LC_ALL, "").
pub fn lc_messages_is_en() -> bool {
    use std::sync::OnceLock;
    static EN: OnceLock<bool> = OnceLock::new();
    *EN.get_or_init(|| {
        let Ok(out) = std::process::Command::new("locale")
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
        else {
            return false;
        };
        if !out.status.success() {
            return false;
        }
        let s = String::from_utf8_lossy(&out.stdout);
        s.lines().any(|l| {
            l.strip_prefix("LC_MESSAGES=")
                .map(|v| v.trim().trim_matches('"').starts_with("en_"))
                .unwrap_or(false)
        })
    })
}
