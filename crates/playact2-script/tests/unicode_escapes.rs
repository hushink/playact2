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
fn hex_and_unicode_escapes_decode() {
    assert_eq!(eval(r"'\x41\x42'"), ScriptValue::String("AB".into()));
    assert_eq!(eval(r"'\u{1F600}'"), ScriptValue::String("😀".into()));
    assert_eq!(eval(r"'\u{0041}'"), ScriptValue::String("A".into()));
    assert_eq!(eval(r"'\x7f'"), ScriptValue::String("\u{7f}".into()));
    assert_eq!(eval(r"'a\u{20AC}b'"), ScriptValue::String("a€b".into()));
}

#[test]
fn invalid_hex_and_unicode_escapes_are_parse_errors() {
    for source in [
        r"'\x4'",
        r"'\xGG'",
        r"'\u{}'",
        r"'\u{110000}'",
        r"'\u{D800}'",
        r"'\u{1234567}'",
        r"'\u41'",
        r"'\u{41'",
    ] {
        let err = Script::parse(source).unwrap_err();
        assert!(
            matches!(&err, ScriptError::Parse(message) if message.to_lowercase().contains("escape")),
            "{source}: {err:?}"
        );
    }
}
