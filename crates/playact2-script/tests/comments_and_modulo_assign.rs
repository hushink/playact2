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
fn line_and_block_comments_are_ignored() {
    let source = r#"
        // leading line comment with "quote and ;
        let x = 1 + /* inline block */ 2; // trailing line comment
        /* multi-line
           block comment */
        x /* before eof */"#;
    assert_eq!(eval(source), ScriptValue::Int(3));
    assert_eq!(eval("// only a comment\n1 // tail"), ScriptValue::Int(1));
    assert_eq!(eval("1/**/+2"), ScriptValue::Int(3));

    let err = Script::parse("let x = 1 /* never closed").unwrap_err();
    assert!(
        matches!(&err, ScriptError::Parse(message) if message.to_lowercase().contains("comment")),
        "{err:?}"
    );
}

#[test]
fn modulo_compound_assignment_updates_existing_variable() {
    assert_eq!(eval("let x = 10; x %= 3; x"), ScriptValue::Int(1));
    assert_eq!(eval("let x = 7.5; x %= 2; x"), ScriptValue::Double(1.5));

    let mut bb = Blackboard::new();
    let mut env = BlackboardEnv::new(&mut bb);
    let err = Script::parse("x %= 2").unwrap().eval(&mut env).unwrap_err();
    assert!(
        matches!(&err, ScriptError::Eval(message) if message.contains('x')),
        "{err:?}"
    );

    let mut bb = Blackboard::new();
    let mut env = BlackboardEnv::new(&mut bb);
    let err = Script::parse("let x = 5; x %= 0")
        .unwrap()
        .eval(&mut env)
        .unwrap_err();
    assert!(
        matches!(&err, ScriptError::Eval(message) if message.to_lowercase().contains("division by zero")),
        "{err:?}"
    );
    assert!(matches!(
        Script::parse("1 %= 2"),
        Err(ScriptError::Parse(_))
    ));
}
