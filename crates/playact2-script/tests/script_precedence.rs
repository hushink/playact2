use playact2_script::{Script, ScriptValue};

fn eval(source: &str) -> ScriptValue {
    let mut blackboard = playact2::Blackboard::new();
    let mut env = playact2_script::BlackboardEnv::new(&mut blackboard);
    match Script::parse(source).and_then(|script| script.eval(&mut env)) {
        Ok(value) => value,
        Err(err) => panic!("script `{source}` failed: {err}"),
    }
}

#[test]
fn bitwise_and_comparison_precedence_matches_upstream() {
    assert_eq!(eval("6 | 3 & 5"), ScriptValue::Int(7));
    assert_eq!(eval("3 | 1 ^ 2"), ScriptValue::Int(1));
    assert_eq!(eval("12 & 10 | 1 ^ 3"), ScriptValue::Int(10));
    assert_eq!(eval("1 & 2 | 4"), ScriptValue::Int(4));
    assert_eq!(eval("~0 & 0xFF"), ScriptValue::Int(255));

    assert_eq!(eval("2 & 1 == 0"), ScriptValue::Int(1));
    assert_eq!(eval("1 | 2 == 3"), ScriptValue::Int(1));
    assert_eq!(eval("2 ^ 1 == 3"), ScriptValue::Int(1));
    assert_eq!(eval("2 & 1 == 0 && true"), ScriptValue::Int(1));
    assert_eq!(eval("1 & 3 == 1 < 2"), ScriptValue::Int(1));
    assert_eq!(eval("4 & 1 == 0 < 1"), ScriptValue::Int(1));
}

#[test]
fn logical_and_arithmetic_precedence() {
    assert_eq!(eval("true && (6 | 0)"), ScriptValue::Int(1));
    assert_eq!(eval("false || true && true"), ScriptValue::Int(1));
    assert_eq!(eval("false && true || true"), ScriptValue::Int(1));
    assert_eq!(eval("true || false && false"), ScriptValue::Int(1));
    assert_eq!(eval("(2 + 3) * 4"), ScriptValue::Int(20));
    assert_eq!(eval("2 * (3 + 4)"), ScriptValue::Int(14));
    assert_eq!(eval("2 + 3 * 4 == 14"), ScriptValue::Int(1));
}
