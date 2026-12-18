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

fn eval_err(source: &str) -> ScriptError {
    let mut env = MemoryEnv::default();
    match Script::parse(source).and_then(|script| script.eval(&mut env)) {
        Ok(value) => panic!("expected error for `{source}`, got {value:?}"),
        Err(err) => err,
    }
}

#[test]
fn bitwise_complement_is_not_supported_by_rhai_syntax() {
    for source in ["~0", "~5", "~x"] {
        assert!(
            matches!(Script::parse(source), Err(ScriptError::Parse(_))),
            "expected parse error for `{source}`"
        );
    }
}

#[test]
fn missing_variable_is_reported() {
    let err = eval_err("missing");
    assert!(matches!(err, ScriptError::Eval(_)), "{err}");
    assert!(err.to_string().contains("missing"), "{err}");
}

#[test]
fn string_builtin_formats_doubles_with_shortest_general_form() {
    assert_eq!(eval("string(0.00001)"), ScriptValue::String("1e-05".into()));
    assert_eq!(
        eval("string(-0.00001)"),
        ScriptValue::String("-1e-05".into())
    );
    assert_eq!(
        eval("string(0.000025)"),
        ScriptValue::String("2.5e-05".into())
    );
    assert_eq!(eval("string(0.0001)"), ScriptValue::String("0.0001".into()));
    assert_eq!(
        eval("string(1.0 / 100000.0)"),
        ScriptValue::String("1e-05".into())
    );
    assert_eq!(eval("string(1.0)"), ScriptValue::String("1".into()));
    assert_eq!(eval("string(100.0)"), ScriptValue::String("100".into()));
    assert_eq!(eval("string(0.25)"), ScriptValue::String("0.25".into()));
    assert_eq!(eval("string(0.0 * -1.0)"), ScriptValue::String("0".into()));
    assert_eq!(eval("string(0.0 / 0.0)"), ScriptValue::String("nan".into()));
    assert_eq!(eval("string(1.0 / 0.0)"), ScriptValue::String("inf".into()));
    assert_eq!(
        eval("string(-1.0 / 0.0)"),
        ScriptValue::String("-inf".into())
    );
}
