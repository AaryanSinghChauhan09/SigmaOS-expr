#![forbid(unsafe_code)]

const HELP: &str = r#"Usage: expr EXPRESSION
  or:  expr OPTION

      --help        display this help and exit
      --version     output version information and exit

Print the value of EXPRESSION to standard output.  A blank line below
separates increasing precedence groups.  EXPRESSION may be:

  ARG1 | ARG2       ARG1 if it is neither null nor 0, otherwise ARG2

  ARG1 & ARG2       ARG1 if neither argument is null or 0, otherwise 0

  ARG1 < ARG2       ARG1 is less than ARG2
  ARG1 <= ARG2      ARG1 is less than or equal to ARG2
  ARG1 = ARG2       ARG1 is equal to ARG2
  ARG1 != ARG2      ARG1 is unequal to ARG2
  ARG1 >= ARG2      ARG1 is greater than or equal to ARG2
  ARG1 > ARG2       ARG1 is greater than ARG2

  ARG1 + ARG2       arithmetic sum of ARG1 and ARG2
  ARG1 - ARG2       arithmetic difference of ARG1 and ARG2

  ARG1 * ARG2       arithmetic product of ARG1 and ARG2
  ARG1 / ARG2       arithmetic quotient of ARG1 divided by ARG2
  ARG1 % ARG2       arithmetic remainder of ARG1 divided by ARG2

  STRING : REGEXP   anchored pattern match of REGEXP in STRING

  match STRING REGEXP        same as STRING : REGEXP
  substr STRING POS LENGTH   substring of STRING, POS counted from 1
  index STRING CHARS         index in STRING where any CHARS is found, or 0
  length STRING              length of STRING
  + TOKEN                    interpret TOKEN as a string, even if it is a
                               keyword like 'match' or an operator like '/'

  ( EXPRESSION )             value of EXPRESSION

Beware that many operators need to be escaped or quoted for shells.
Comparisons are arithmetic if both ARGs are numbers, else lexicographical.
Pattern matches return the string matched between \( and \) or null; if
\( and \) are not used, they return the number of characters matched or 0.

Exit status is 0 if EXPRESSION is neither null nor 0, 1 if EXPRESSION is null
or 0, 2 if EXPRESSION is syntactically invalid, and 3 if an error occurred.
"#;

const VERSION: &str = "expr (GNU coreutils) 9.4\nCopyright (C) 2023 Free Software Foundation, Inc.\nLicense GPLv3+: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>.\nThis is free software: you are free to change and redistribute it.\nThere is NO WARRANTY, to the extent permitted by law.\n\nWritten by Mike Parker, James Youngman, and Paul Eggert.\n";

fn prog() -> String {
    std::env::args().next().unwrap_or_else(|| "expr".into())
}

fn usage(status: i32) -> ! {
    if status != 0 {
        eprintln!("Try '{} --help' for more information.", prog());
    }
    std::process::exit(status);
}

fn main() {
    let mut argv: Vec<String> = std::env::args().skip(1).collect();
    // GNU parse_long_options: only argv[1] is examined; it must be a
    // (possibly proper) prefix of --help or --version.  '--' skips itself.
    if let Some(first) = argv.first() {
        if first == "--" {
            argv.remove(0);
        } else if first.starts_with("--") && !first.contains('=') {
            let body = &first[2..];
            if !body.is_empty() && "help".starts_with(body) {
                let p = prog();
                let h = HELP
                    .replacen("expr EXPRESSION", &format!("{p} EXPRESSION"), 1)
                    .replacen("or:  expr OPTION", &format!("or:  {p} OPTION"), 1);
                print!("{h}");
                println!();
                println!("GNU coreutils online help: <https://www.gnu.org/software/coreutils/>");
                if !sigmaos_expr::lc_messages_is_en() {
                    println!(
                        "Report any translation bugs to <https://translationproject.org/team/>"
                    );
                }
                println!("Full documentation <https://www.gnu.org/software/coreutils/expr>");
                println!("or available locally via: info '(coreutils) expr invocation'");
                return;
            }
            if !body.is_empty() && "version".starts_with(body) {
                let p = prog();
                print!(
                    "{}",
                    VERSION.replacen("expr (GNU coreutils)", &format!("{p} (GNU coreutils)"), 1)
                );
                return;
            }
        }
    }
    if argv.is_empty() {
        eprintln!("{}: missing operand", prog());
        usage(2);
    }
    std::process::exit(sigmaos_expr::expr_main_pub(&argv));
}
