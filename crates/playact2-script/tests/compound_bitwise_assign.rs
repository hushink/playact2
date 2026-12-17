use playact2::Blackboard;
use playact2_script::{BlackboardEnv, Script, ScriptError, ScriptValue};

fn eval(source: &str) -> ScriptValue {
    let mut bb = Blackboard::new();
    let mut env = BlackboardEnv::new(&mut bb);
    Script::parse(source)
        .and_then(|script| script.eval(&mut env))
        .expect("script should evaluate")
}

fn eval_err(source: &str) -> ScriptError {
    let mut bb = Blackboard::new();
    let mut env = BlackboardEnv::new(&mut bb);
    match Script::parse(source).and_then(|script| script.eval(&mut env)) {
        Ok(value) => panic!("expected error for `{source}`, got {value:?}"),
        Err(err) => err,
    }
}

#[test]
fn bitwise_compound_assignments_update_existing_variable() {
    assert_eq!(eval("x := 6; x &= 3; x"), ScriptValue::Int(2));
    assert_eq!(eval("x := 1; x |= 6; x"), ScriptValue::Int(7));
    assert_eq!(eval("x := 5; x ^= 3; x"), ScriptValue::Int(6));

    let err = eval_err("x &= 1");
    assert!(
        matches!(&err, ScriptError::Eval(message) if message.contains("not defined")),
        "{err:?}"
    );
    let err = eval_err("x := 1.5; x &= 1");
    assert!(
        matches!(&err, ScriptError::Eval(message) if message.contains("bitwise")),
        "{err:?}"
    );
    assert!(matches!(
        Script::parse("1 &= 2"),
        Err(ScriptError::Parse(_))
    ));
}
