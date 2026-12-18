use std::collections::HashMap;

use playact2_script::{Script, ScriptEnv, ScriptError, ScriptValue};

#[derive(Default)]
struct MemoryEnv {
    vars: HashMap<String, ScriptValue>,
}

impl ScriptEnv for MemoryEnv {
    fn get(&self, name: &str) -> Result<Option<ScriptValue>, ScriptError> {
        Ok(self.vars.get(name).cloned())
    }

    fn set(&mut self, name: &str, value: &ScriptValue) -> Result<(), ScriptError> {
        if let Some(existing) = self.vars.get(name)
            && std::mem::discriminant(existing) != std::mem::discriminant(value)
        {
            return Err(ScriptError::Eval(format!("type mismatch for '{name}'")));
        }
        self.vars.insert(name.to_string(), value.clone());
        Ok(())
    }
}

fn eval(source: &str) -> ScriptValue {
    let mut env = MemoryEnv::default();
    match Script::parse(source).and_then(|script| script.eval(&mut env)) {
        Ok(value) => value,
        Err(err) => panic!("script `{source}` failed: {err}"),
    }
}

fn parse_err(source: &str) {
    assert!(
        Script::parse(source).is_err(),
        "expected parse error for `{source}`"
    );
}

#[test]
fn associativity_and_mixed_precedence() {
    assert_eq!(eval("5 - 2 + 1"), ScriptValue::Int(4));
    assert_eq!(eval("10 - 3 - 2"), ScriptValue::Int(5));
    assert_eq!(eval("2 + 3 - 1"), ScriptValue::Int(4));
    assert_eq!(eval("12 / 3 / 2"), ScriptValue::Int(2));
    assert_eq!(eval("12 / 3.0 * 2"), ScriptValue::Double(8.0));
    assert_eq!(eval("2 + 3 * 4 - 1"), ScriptValue::Int(13));
    assert_eq!(
        eval("let A = \"hello\"; let B = \" world\"; A + B"),
        ScriptValue::String("hello world".into())
    );
    assert_eq!(
        eval("let A = \"hello\"; let B = \" world\"; A + \" \" + B"),
        ScriptValue::String("hello  world".into())
    );
}

#[test]
fn negative_numbers_in_comparisons_and_assignments() {
    assert_eq!(eval("let A = 0; A != -1"), ScriptValue::Int(1));
    assert_eq!(eval("let A = -1; A != -1"), ScriptValue::Int(0));
    assert_eq!(eval("let A = 0; A == -1"), ScriptValue::Int(0));
    assert_eq!(eval("let A = 0; A > -1"), ScriptValue::Int(1));
    assert_eq!(eval("let A = 0; A < -1"), ScriptValue::Int(0));
    assert_eq!(eval("-3 < -2"), ScriptValue::Int(1));
    assert_eq!(eval("let A = -5; A + 2"), ScriptValue::Int(-3));
}

#[test]
fn newlines_and_tokenizer_edge_cases() {
    assert_eq!(eval("let A = 5;\nlet B = 6;\nA + B"), ScriptValue::Int(11));
    assert_eq!(eval("\"65\" + \"66\""), ScriptValue::String("6566".into()));
    assert_eq!(
        eval("let A = \"65\"; let B = \"66\"; A + B"),
        ScriptValue::String("6566".into())
    );
    assert_eq!(eval("1 + 2"), ScriptValue::Int(3));

    for invalid in [
        "0x", "0xG", "3e", "3e+", "\"hello", "0X100.", "65.43foo", "1.2.3",
    ] {
        parse_err(invalid);
    }

    let mut large_invalid = String::new();
    for _ in 0..10 {
        large_invalid.push_str("+6e66>6666.6+66\r6>6;6e62=6+6e66>66666\"; en\";o\";o\"; en\"; ");
        large_invalid.push_str("\u{7f}n\u{7f}r;6.6+66.H>6+6\u{80}6\u{1e};@e66");
    }
    assert!(Script::parse(&large_invalid).is_err());
}

#[test]
fn double_equality_follows_rhai_semantics() {
    assert_eq!(eval("0.1 + 0.2 == 0.3"), ScriptValue::Int(1));
    assert_eq!(eval("0.1 + 0.2 != 0.3"), ScriptValue::Int(0));
    assert_eq!(eval("1.0 == 1.00000001"), ScriptValue::Int(0));
    assert_eq!(eval("1.0 == 1.0001"), ScriptValue::Int(0));
    assert_eq!(eval("\"1.0\" == 1.0"), ScriptValue::Int(0));
    assert_eq!(eval("3.5 == 3.5000001"), ScriptValue::Int(0));
    assert_eq!(eval("3.5 < 3.5000001"), ScriptValue::Int(1));
    assert_eq!(eval("3.5 < 3.5001"), ScriptValue::Int(1));
}

#[test]
fn comparison_chains_use_logical_and_in_rhai() {
    assert_eq!(eval("1 < 2 && 2 < 3"), ScriptValue::Int(1));
    assert_eq!(eval("3 < 2 && 2 < 1"), ScriptValue::Int(0));
    assert_eq!(eval("3 > 2 && 2 > 1"), ScriptValue::Int(1));
    assert_eq!(eval("1 < 2 && 2 == 2"), ScriptValue::Int(1));
    assert_eq!(eval("2 == 2 && 2 < 3"), ScriptValue::Int(1));
    assert_eq!(eval("let x = 5; 1 < x && x < 10"), ScriptValue::Int(1));
    assert_eq!(eval("\"a\" < \"b\" && \"b\" < \"c\""), ScriptValue::Int(1));
    assert_eq!(eval("1 < 2 && 2 <= 2"), ScriptValue::Int(1));
}
