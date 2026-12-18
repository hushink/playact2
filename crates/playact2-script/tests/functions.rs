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
fn builtin_function_calls_evaluate() {
    assert_eq!(eval("abs(-7)"), ScriptValue::Int(7));
    assert_eq!(eval("abs(-2.5)"), ScriptValue::Double(2.5));
    assert_eq!(eval("min(3, 5)"), ScriptValue::Int(3));
    assert_eq!(eval("max(3, 5)"), ScriptValue::Int(5));
    assert_eq!(eval("max(3, 5.0)"), ScriptValue::Double(5.0));
    assert_eq!(eval("min(\"4\", 2)"), ScriptValue::Int(2));
    assert_eq!(eval("max(abs(-3), 2)"), ScriptValue::Int(3));
    assert_eq!(eval("min(1, 2) + max(3, 4)"), ScriptValue::Int(5));

    assert_eq!(eval("int(3.9)"), ScriptValue::Int(3));
    assert_eq!(eval("int(-3.9)"), ScriptValue::Int(-3));
    assert_eq!(eval("int(\"42\")"), ScriptValue::Int(42));
    assert_eq!(eval("double(2)"), ScriptValue::Double(2.0));
    assert_eq!(eval("double(\"2.5\")"), ScriptValue::Double(2.5));
    assert_eq!(eval("string(42)"), ScriptValue::String("42".into()));
    assert_eq!(eval("string(2.5)"), ScriptValue::String("2.5".into()));
    assert_eq!(eval("string(\"x\")"), ScriptValue::String("x".into()));
}

#[test]
fn builtin_function_errors_and_parse_errors() {
    let err = eval_err("unknown(1)");
    assert!(
        matches!(&err, ScriptError::Eval(message) if message.contains("unknown")),
        "{err:?}"
    );
    let err = eval_err("abs(1, 2)");
    assert!(
        matches!(&err, ScriptError::Eval(message) if message.contains("abs")),
        "{err:?}"
    );
    let err = eval_err("min(1)");
    assert!(
        matches!(&err, ScriptError::Eval(message) if message.contains("min")),
        "{err:?}"
    );
    let err = eval_err("int(\"abc\")");
    assert!(
        matches!(&err, ScriptError::Eval(message) if message.contains("convert")),
        "{err:?}"
    );
    let err = eval_err("int(1.0 / 0.0)");
    assert!(
        matches!(&err, ScriptError::Eval(message) if message.contains("convert")),
        "{err:?}"
    );
    let err = eval_err("let x = -9223372036854775807; x -= 1; abs(x)");
    assert!(
        matches!(&err, ScriptError::Eval(message) if message.to_lowercase().contains("overflow")),
        "{err:?}"
    );

    assert!(matches!(
        Script::parse("min(1, 2"),
        Err(ScriptError::Parse(_))
    ));
    assert!(matches!(Script::parse("1, 2"), Err(ScriptError::Parse(_))));
    let mut bb = Blackboard::new();
    let mut env = BlackboardEnv::new(&mut bb);
    assert!(Script::parse("min(1,)").unwrap().eval(&mut env).is_err());
}
