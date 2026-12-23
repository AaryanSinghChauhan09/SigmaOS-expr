# AGENTS.md — SigmaOS-expr

## Build & Test

```sh
cargo build
cargo test
cargo clippy -- -D warnings
cargo fmt --check
```

## Rules

- No unsafe code (`#![forbid(unsafe_code)]`).
- No hardcoded secrets — env vars or secret manager only.
- GPL-3.0-or-later. SigmaOS identity only; no upstream project references.
- Single `main` branch; tests follow AAA pattern.
- Component manifest: `COMPONENT.toml`. Interconnect: `tools-sigmaos.sh`.
- NO DEMO & NO STUB — real working code only.
- Fidelity target: byte-identical observable behaviour vs the reference
  tool where applicable.

## Component notes

- expr(1)-compatible expression evaluator: faithful port of GNU
  coreutils 9.4 expr.c — num-bigint arithmetic (mpz_tdiv semantics),
  eval1..eval7 precedence chain with lazy &/| evaluation, length/index/
  substr/match keywords, multibyte string ops (glibc mbuiter semantics),
  and a hand-written POSIX BRE engine (`:`/`match`): \(...\) groups,
  \| alternation, \+ \? \{n,m\} intervals, \1-\9 backrefs, GNU
  word/space/boundary ops, locale-aware [:class:] (glibc isw* tables in
  src/classes.rs), collation-ordered bracket ranges, leftmost-longest
  matching. strcoll is a two-key approximation of glibc en_US collation
  (strcoll_key for comparisons, range_key for bracket ranges); exotic
  non-Latin sequences may differ. Differential contract: byte-identical
  stdout/stderr/exit vs GNU expr 9.4.

## Repository Skill

- Read `.agents/skills/sigmaos-expr-maintenance/SKILL.md` before changing code, tests, manifests, or documentation.
- Also load `~/.agents/skills/sigmaos-universal-component-maintenance/SKILL.md` (universal rules for all SigmaOS repos).
- Also load `~/.agents/skills/sigmaos-engineering-principles-extended/SKILL.md` (domain-specific rules).
- Also load `.agents/skills/sigmaos-debian-mint-parity/SKILL.md`, `.agents/skills/sigmaos-testing-and-verification/SKILL.md`, and `.agents/skills/sigmaos-docs-wiki-and-security/SKILL.md`.
