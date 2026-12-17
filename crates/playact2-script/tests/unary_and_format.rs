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
fn bitwise_complement_operator() {
    assert_eq!(eval("~0"), ScriptValue::Int(-1));
    assert_eq!(eval("~5"), ScriptValue::Int(-6));
    assert_eq!(eval("~-1"), ScriptValue::Int(0));
    assert_eq!(eval("~(2 * 3)"), ScriptValue::Int(-7));
    assert_eq!(eval("~~5"), ScriptValue::Int(5));
    assert_eq!(eval("~true"), ScriptValue::Int(-2));
    assert_eq!(eval("~0x0F"), ScriptValue::Int(-16));
    assert_eq!(eval("x := 3; ~x"), ScriptValue::Int(-4));
}

#[test]
fn bitwise_complement_rejects_non_integers() {
    for source in ["~1.5", "~(0.0 / 0.0)", "~(1.0 / 0.0)", "~'3'", "~missing"] {
        let err = eval_err(source);
        if source == "~missing" {
            assert!(err.to_string().contains("unknown variable"), "{err}");
        } else {
            assert!(matches!(err, ScriptError::Eval(_)), "{source}: {err}");
        }
    }
}

#[test]
fn concat_double_formatting_uses_shortest_general_form() {
    assert_eq!(eval("'' .. 0.00001"), ScriptValue::String("1e-05".into()));
    assert_eq!(eval("'' .. -0.00001"), ScriptValue::String("-1e-05".into()));
    assert_eq!(
        eval("'' .. 0.000025"),
        ScriptValue::String("2.5e-05".into())
    );
    assert_eq!(eval("'' .. 0.0001"), ScriptValue::String("0.0001".into()));
    assert_eq!(
        eval("'' .. (1.0 / 100000.0)"),
        ScriptValue::String("1e-05".into())
    );
    assert_eq!(eval("'' .. 1.0"), ScriptValue::String("1".into()));
    assert_eq!(eval("'' .. 100.0"), ScriptValue::String("100".into()));
    assert_eq!(eval("'' .. 0.25"), ScriptValue::String("0.25".into()));
}
