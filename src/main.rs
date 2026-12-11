#![forbid(unsafe_code)]
use sigmaos_expr::eval;
use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help") {
        println!("Usage: expr EXPRESSION\n\nEvaluate EXPRESSION as an expression, and print the resulting value.\n\nOperators (in order of increasing precedence):\n  |  &  = == != < <= > >=  + -  * / %  - (unary) + - (binary)\nAlso: match STRING REGEX, substr STRING POS LENGTH, index STRING CHARS,\n      length STRING, quote STRING");
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--version") {
        println!("expr (SigmaOS) 0.1.0");
        return ExitCode::SUCCESS;
    }
    if args.is_empty() {
        eprintln!("expr: missing operand");
        eprintln!("Try 'expr --help' for more information.");
        return ExitCode::from(2);
    }
    match eval(&args) {
        Some(v) => {
            println!("{v}");
            // exit 1 if result is 0 or empty
            if v == "0" || v.is_empty() {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            }
        }
        None => {
            eprintln!("expr: syntax error");
            ExitCode::from(2)
        }
    }
}
