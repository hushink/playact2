use playact2::Blackboard;
use playact2_script::{BlackboardEnv, Script, ScriptError, ScriptValue};

fn eval(source: &str) -> ScriptValue {
    let mut bb = Blackboard::new();
    let mut env = BlackboardEnv::new(&mut bb);
    Script::parse(source)
        .and_then(|script| script.eval(&mut env))
        .expect("script should evaluate")
}

#[test]
fn string_escape_sequences_are_decoded() {
    assert_eq!(
        eval(r#""line1\nline2""#),
        ScriptValue::String("line1\nline2".into())
    );
    assert_eq!(
        eval(r#""tab:\tquote:\"slash:\\""#),
        ScriptValue::String("tab:\tquote:\"slash:\\".into())
    );
    assert_eq!(eval(r#""it's""#), ScriptValue::String("it's".into()));
    assert_eq!(eval(r#""a\rb""#), ScriptValue::String("a\rb".into()));
    assert_eq!(eval(r#""\\n""#), ScriptValue::String("\\n".into()));
    assert_eq!(eval("\"héllo\""), ScriptValue::String("héllo".into()));
}

#[test]
fn invalid_escape_sequences_are_parse_errors() {
    let err = Script::parse(r#""\q""#).unwrap_err();
    assert!(
        matches!(&err, ScriptError::Parse(message) if message.to_lowercase().contains("escape")),
        "{err:?}"
    );
    assert!(matches!(
        Script::parse(r#""abc\"#),
        Err(ScriptError::Parse(_))
    ));
}
