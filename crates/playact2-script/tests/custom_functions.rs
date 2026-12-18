use std::collections::HashMap;

use playact2_script::{Script, ScriptEnv, ScriptError, ScriptValue};

#[derive(Default)]
struct FunctionEnv {
    vars: HashMap<String, ScriptValue>,
}

impl ScriptEnv for FunctionEnv {
    fn get(&self, name: &str) -> Result<Option<ScriptValue>, ScriptError> {
        Ok(self.vars.get(name).cloned())
    }

    fn set(&mut self, name: &str, value: &ScriptValue) -> Result<(), ScriptError> {
        self.vars.insert(name.to_string(), value.clone());
        Ok(())
    }

    fn call_function(
        &mut self,
        name: &str,
        args: &[ScriptValue],
    ) -> Option<Result<ScriptValue, ScriptError>> {
        match name {
            "double_it" => Some(match args {
                [ScriptValue::Int(value)] => value
                    .checked_mul(2)
                    .map(ScriptValue::Int)
                    .ok_or_else(|| ScriptError::Eval("integer overflow in double_it".into())),
                _ => Err(ScriptError::Eval("double_it expects one integer".into())),
            }),
            "fail" => Some(Err(ScriptError::Eval("custom failure".into()))),
            "abs" => Some(Ok(ScriptValue::Int(-1))),
            _ => None,
        }
    }
}

fn eval_with_env(source: &str) -> (Result<ScriptValue, ScriptError>, FunctionEnv) {
    let mut env = FunctionEnv::default();
    let result = Script::parse(source).and_then(|script| script.eval(&mut env));
    (result, env)
}

fn eval(source: &str) -> ScriptValue {
    eval_with_env(source).0.expect("script should evaluate")
}

fn eval_err(source: &str) -> ScriptError {
    match eval_with_env(source).0 {
        Ok(value) => panic!("expected error for `{source}`, got {value:?}"),
        Err(err) => err,
    }
}

#[test]
fn custom_env_functions_extend_builtins() {
    assert_eq!(eval("double_it(21)"), ScriptValue::Int(42));
    assert_eq!(eval("max(double_it(2), 3)"), ScriptValue::Int(4));
    assert_eq!(eval("x := double_it(5); x"), ScriptValue::Int(10));
    assert_eq!(
        eval("string(double_it(3))"),
        ScriptValue::String("6".into())
    );
    // Built-in functions take precedence over environment custom functions with the same name.
    assert_eq!(eval("abs(-3)"), ScriptValue::Int(3));
}

#[test]
fn custom_env_function_errors_are_reported() {
    let err = eval_err("double_it('x')");
    assert!(
        matches!(&err, ScriptError::Eval(message) if message.contains("double_it")),
        "{err:?}"
    );
    let err = eval_err("fail()");
    assert!(
        matches!(&err, ScriptError::Eval(message) if message.contains("custom failure")),
        "{err:?}"
    );
    let err = eval_err("missing(1)");
    assert!(
        matches!(&err, ScriptError::Eval(message) if message.contains("unknown function")),
        "{err:?}"
    );
}
