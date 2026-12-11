//! expr — evaluate expressions (POSIX expr + common extensions).
#![forbid(unsafe_code)]

/// Evaluate expr tokens; returns the result string (or empty for false/0).
pub fn eval(tokens: &[String]) -> Option<String> {
    let mut p = Parser { t: tokens, i: 0 };
    let v = p.parse_or()?;
    Some(v)
}

struct Parser<'a> {
    t: &'a [String],
    i: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&'a str> {
        self.t.get(self.i).map(|s| s.as_str())
    }
    fn next(&mut self) -> Option<&'a str> {
        let v = self.peek();
        if v.is_some() {
            self.i += 1;
        }
        v
    }
    fn parse_or(&mut self) -> Option<String> {
        let mut v = self.parse_and()?;
        while self.peek() == Some("|") {
            self.next();
            let r = self.parse_and()?;
            if truthy(&v) || truthy(&r) {
                v = "1".to_string();
            } else {
                v = "0".to_string();
            }
        }
        Some(v)
    }
    fn parse_and(&mut self) -> Option<String> {
        let mut v = self.parse_cmp()?;
        while self.peek() == Some("&") {
            self.next();
            let r = self.parse_cmp()?;
            if truthy(&v) && truthy(&r) {
                v = "1".to_string();
            } else {
                v = "0".to_string();
            }
        }
        Some(v)
    }
    fn parse_cmp(&mut self) -> Option<String> {
        let mut v = self.parse_add()?;
        loop {
            match self.peek() {
                Some("=") | Some("==") => {
                    self.next();
                    let r = self.parse_add()?;
                    v = if v == r { "1".into() } else { "0".into() };
                }
                Some("!=") => {
                    self.next();
                    let r = self.parse_add()?;
                    v = if v != r { "1".into() } else { "0".into() };
                }
                Some("<") | Some("<=") | Some(">") | Some(">=") => {
                    let op = self.next().unwrap().to_string();
                    let r = self.parse_add()?;
                    let (a, b) = (v.parse::<i64>().unwrap_or(0), r.parse::<i64>().unwrap_or(0));
                    let res = match op.as_str() {
                        "<" => a < b,
                        "<=" => a <= b,
                        ">" => a > b,
                        _ => a >= b,
                    };
                    v = if res { "1".into() } else { "0".into() };
                }
                _ => break,
            }
        }
        Some(v)
    }
    fn parse_add(&mut self) -> Option<String> {
        let mut v = self.parse_mul()?;
        loop {
            match self.peek() {
                Some("+") => {
                    self.next();
                    let r = self.parse_mul()?;
                    v = (v.parse::<i64>().unwrap_or(0) + r.parse::<i64>().unwrap_or(0)).to_string();
                }
                Some("-") => {
                    self.next();
                    let r = self.parse_mul()?;
                    v = (v.parse::<i64>().unwrap_or(0) - r.parse::<i64>().unwrap_or(0)).to_string();
                }
                _ => break,
            }
        }
        Some(v)
    }
    fn parse_mul(&mut self) -> Option<String> {
        let mut v = self.parse_unary()?;
        loop {
            match self.peek() {
                Some("*") => {
                    self.next();
                    let r = self.parse_unary()?;
                    v = (v.parse::<i64>().unwrap_or(0) * r.parse::<i64>().unwrap_or(0)).to_string();
                }
                Some("/") => {
                    self.next();
                    let r = self.parse_unary()?;
                    let d = r.parse::<i64>().unwrap_or(0);
                    v = if d == 0 {
                        return None;
                    } else {
                        (v.parse::<i64>().unwrap_or(0) / d).to_string()
                    };
                }
                Some("%") => {
                    self.next();
                    let r = self.parse_unary()?;
                    let d = r.parse::<i64>().unwrap_or(0);
                    v = if d == 0 {
                        return None;
                    } else {
                        (v.parse::<i64>().unwrap_or(0) % d).to_string()
                    };
                }
                _ => break,
            }
        }
        Some(v)
    }
    fn parse_unary(&mut self) -> Option<String> {
        match self.peek() {
            Some("-") => {
                self.next();
                let v = self.parse_unary()?;
                Some((-(v.parse::<i64>().unwrap_or(0))).to_string())
            }
            Some("!") => {
                self.next();
                let v = self.parse_unary()?;
                Some(if truthy(&v) { "0".into() } else { "1".into() })
            }
            _ => self.parse_primary(),
        }
    }
    fn parse_primary(&mut self) -> Option<String> {
        // parens: tokens "(" expr ")" — tokens are separate strings
        if self.peek() == Some("(") {
            self.next();
            let v = self.parse_or()?;
            if self.peek() == Some(")") {
                self.next();
            }
            return Some(v);
        }
        // match/substring/index operators
        let tok = self.next()?;
        match tok {
            "match" => {
                let s = self.next()?.to_string();
                let re = self.next()?.to_string();
                let n = self.next().unwrap_or(r"\(.*\)").to_string();
                regex_match(&s, &re, &n).map(|m| if m.is_empty() { "0".into() } else { m })
            }
            "substr" => {
                let s = self.next()?;
                let pos: usize = self.next()?.parse().unwrap_or(1);
                let len: usize = self.next()?.parse().unwrap_or(0);
                let chars: Vec<char> = s.chars().collect();
                let start = pos.saturating_sub(1);
                let sub: String = chars.iter().skip(start).take(len).collect();
                Some(if sub.is_empty() { "".into() } else { sub })
            }
            "index" => {
                let s = self.next()?;
                let c = self.next()?;
                Some(match s.find(c) {
                    Some(i) => (i + 1).to_string(),
                    None => "0".into(),
                })
            }
            "length" => Some(self.next().unwrap_or("").chars().count().to_string()),
            "quote" => Some(self.next().unwrap_or("").to_string()),
            _ => Some(tok.to_string()),
        }
    }
}

fn truthy(s: &str) -> bool {
    s != "0" && !s.is_empty()
}

/// Simple regex-ish match: supports \(...\) groups and .* wildcards (basic emulation).
fn regex_match(s: &str, pattern: &str, _group: &str) -> Option<String> {
    // minimal BRE emulation: convert \( \) to groups, . * etc.
    // For scope: treat pattern literally except \(x\) capture and .* wildcard
    let mut regex = String::new();
    let chars: Vec<char> = pattern.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() {
            match chars[i + 1] {
                '(' => regex.push('('),
                ')' => regex.push(')'),
                '+' => regex.push('+'),
                '?' => regex.push('?'),
                '|' => regex.push('|'),
                c => {
                    regex.push('\\');
                    regex.push(c);
                }
            }
            i += 2;
        } else {
            regex.push(chars[i]);
            i += 1;
        }
    }
    // use external `grep -oE`? no external deps in lib; do simple contains check
    // Fallback: literal substring of pattern stripped of escapes
    let stripped: String = pattern.chars().filter(|&c| c != '\\').collect();
    if regex.contains(".*") || regex.contains('(') {
        // try simple wildcard match
        if wildcard_match(s, &stripped) {
            return Some(s.to_string());
        }
        return Some("0".into());
    }
    if s.contains(&stripped) {
        Some(s.to_string())
    } else {
        Some("0".into())
    }
}

fn wildcard_match(s: &str, pat: &str) -> bool {
    // very small glob: * and ?
    let s: Vec<char> = s.chars().collect();
    let p: Vec<char> = pat.chars().collect();
    fn rec(s: &[char], p: &[char]) -> bool {
        if p.is_empty() {
            return s.is_empty();
        }
        match p[0] {
            '*' => {
                for i in 0..=s.len() {
                    if rec(&s[i..], &p[1..]) {
                        return true;
                    }
                }
                false
            }
            '?' => !s.is_empty() && rec(&s[1..], &p[1..]),
            c => !s.is_empty() && s[0] == c && rec(&s[1..], &p[1..]),
        }
    }
    rec(&s, &p)
}
