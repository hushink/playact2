use playact2::{Blackboard, Key};
use playact2_script::{BlackboardEnv, Script, ScriptError, ScriptValue, eval_script};

#[test]
fn at_prefixed_identifier_parses_and_evaluates_as_full_name() {
    let mut board = Blackboard::new();
    let value = {
        let mut env = BlackboardEnv::new(&mut board);
        eval_script("@answer := 40 + 2; @answer", &mut env).unwrap()
    };
    assert_eq!(value, ScriptValue::Int(42));
    assert_eq!(board.get(&Key::<i64>::new("@answer")).unwrap(), Some(42));
}

#[test]
fn at_prefixed_identifier_is_parsed_but_missing_lookup_is_eval_error() {
    assert!(Script::parse("@bad").is_ok());
    let mut board = Blackboard::new();
    board.set(&Key::<i64>::new("bad"), 5).unwrap();
    let mut env = BlackboardEnv::new(&mut board);
    let err = eval_script("@bad", &mut env).unwrap_err();
    assert!(matches!(err, ScriptError::Eval(_)), "{err}");
    assert!(err.to_string().contains("@bad"), "{err}");
}
