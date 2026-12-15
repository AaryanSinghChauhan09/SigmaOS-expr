use std::process::Command;

fn run(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_expr"))
        .args(args)
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn arithmetic_and_precedence() {
    assert_eq!(
        run(&["1", "+", "2", "*", "3"]),
        (0, "7\n".into(), String::new())
    );
    assert_eq!(run(&["10", "/", "3"]), (0, "3\n".into(), String::new()));
    assert_eq!(run(&["-7", "/", "3"]), (0, "-2\n".into(), String::new()));
    assert_eq!(run(&["-7", "%", "3"]), (0, "-1\n".into(), String::new()));
    assert_eq!(
        run(&["2", "*", "99999999999999999999999999"]),
        (0, "199999999999999999999999998\n".into(), String::new())
    );
}

#[test]
fn keywords() {
    assert_eq!(run(&["length", "hello"]), (0, "5\n".into(), String::new()));
    assert_eq!(run(&["length", "héllo"]), (0, "5\n".into(), String::new()));
    assert_eq!(
        run(&["index", "hello", "lo"]),
        (0, "3\n".into(), String::new())
    );
    assert_eq!(
        run(&["index", "hello", "z"]),
        (1, "0\n".into(), String::new())
    );
    assert_eq!(
        run(&["substr", "hello", "2", "3"]),
        (0, "ell\n".into(), String::new())
    );
    assert_eq!(
        run(&["substr", "hello", "0", "3"]),
        (1, "\n".into(), String::new())
    );
}

#[test]
fn match_operator() {
    assert_eq!(run(&["abc", ":", "a.*"]), (0, "3\n".into(), String::new()));
    assert_eq!(run(&["abc", ":", "b.*"]), (1, "0\n".into(), String::new()));
    assert_eq!(
        run(&["abc", ":", "\\(a*\\)bc"]),
        (0, "a\n".into(), String::new())
    );
    assert_eq!(
        run(&["abc", ":", "x\\(a*\\)"]),
        (1, "\n".into(), String::new())
    );
    let (rc, out, _) = run(&["match", "hello", "h\\(e*\\)l"]);
    assert_eq!((rc, out.as_str()), (0, "e\n"));
}

#[test]
fn logic_and_exit_codes() {
    assert_eq!(run(&["0", "|"]).0, 2);
    assert_eq!(run(&["0", "|", "5"]), (0, "5\n".into(), String::new()));
    assert_eq!(run(&["5", "&", "3"]), (0, "5\n".into(), String::new()));
    assert_eq!(run(&["0", "&", "3"]), (1, "0\n".into(), String::new()));
    assert_eq!(run(&["-"]), (0, "-\n".into(), String::new()));
}

#[test]
fn syntax_errors() {
    let (rc, _, err) = run(&["1", "!="]);
    assert_eq!(rc, 2);
    assert!(err.contains("missing argument"));
    let (rc, _, err) = run(&["1", "2"]);
    assert_eq!(rc, 2);
    assert!(err.contains("unexpected argument"));
    let (rc, _, _) = run(&["1", "/", "0"]);
    assert_eq!(rc, 2);
}
