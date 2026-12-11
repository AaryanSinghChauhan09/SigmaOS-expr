use pretty_assertions::assert_eq;
use sigmaos_expr::eval;

fn t(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn arithmetic() {
    assert_eq!(eval(&t(&["1", "+", "2"])), Some("3".into()));
    assert_eq!(eval(&t(&["5", "*", "3"])), Some("15".into()));
    assert_eq!(eval(&t(&["10", "/", "3"])), Some("3".into()));
    assert_eq!(eval(&t(&["10", "%", "3"])), Some("1".into()));
    assert_eq!(eval(&t(&["-", "5"])), Some("-5".into()));
}

#[test]
fn comparisons() {
    assert_eq!(eval(&t(&["1", "=", "1"])), Some("1".into()));
    assert_eq!(eval(&t(&["1", "!=", "2"])), Some("1".into()));
    assert_eq!(eval(&t(&["3", ">", "2"])), Some("1".into()));
}

#[test]
fn logic() {
    assert_eq!(eval(&t(&["1", "|", "0"])), Some("1".into()));
    assert_eq!(eval(&t(&["0", "&", "1"])), Some("0".into()));
    assert_eq!(eval(&t(&["!", "0"])), Some("1".into()));
}

#[test]
fn functions() {
    assert_eq!(eval(&t(&["length", "hello"])), Some("5".into()));
    assert_eq!(eval(&t(&["substr", "hello", "2", "3"])), Some("ell".into()));
    assert_eq!(eval(&t(&["index", "hello", "l"])), Some("3".into()));
}
