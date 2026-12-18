use playact2_script::{Script, ScriptError};

#[test]
fn at_prefixed_identifiers_are_rejected_by_rhai_syntax() {
    assert!(matches!(
        Script::parse("@answer = 40 + 2; @answer"),
        Err(ScriptError::Parse(_))
    ));
    assert!(matches!(Script::parse("@bad"), Err(ScriptError::Parse(_))));
}
