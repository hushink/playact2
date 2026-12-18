use std::collections::HashMap;

use playact2::{Blackboard, Key};
use playact2_script::{
    BlackboardEnv, Script, ScriptEnums, ScriptEnv, ScriptError, ScriptValue, eval_script,
    validate_script,
};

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

fn eval_env(source: &str) -> (Result<ScriptValue, ScriptError>, MemoryEnv) {
    let mut env = MemoryEnv::default();
    let result = Script::parse(source).and_then(|script| script.eval(&mut env));
    (result, env)
}

#[test]
fn rhai_syntax_is_supported() {
    let (result, env) = eval_env("let x = 3; let y = 5; x + y");
    assert_eq!(result.unwrap(), ScriptValue::Int(8));
    assert_eq!(env.vars["x"], ScriptValue::Int(3));
    assert_eq!(env.vars["y"], ScriptValue::Int(5));
}

#[test]
fn rhai_updates_preloaded_env_variables() {
    let mut env = MemoryEnv::default();
    env.vars.insert("x".to_string(), ScriptValue::Int(10));
    let script = Script::parse("x += 5; x").unwrap();
    assert_eq!(script.eval(&mut env).unwrap(), ScriptValue::Int(15));
    assert_eq!(env.vars["x"], ScriptValue::Int(15));
}

#[test]
fn rhai_booleans_map_to_script_int() {
    assert_eq!(eval_env("true").0.unwrap(), ScriptValue::Int(1));
    assert_eq!(eval_env("false").0.unwrap(), ScriptValue::Int(0));
    assert_eq!(eval_env("1 < 2").0.unwrap(), ScriptValue::Int(1));
}

#[test]
fn rhai_strings_and_concatenation() {
    assert_eq!(
        eval_env("\"hello\" + \" \" + \"world\"").0.unwrap(),
        ScriptValue::String("hello world".into())
    );
    assert_eq!(
        eval_env("let label = \"n=\" + 15; label").0.unwrap(),
        ScriptValue::String("n=15".into())
    );
}

#[test]
fn rhai_builtin_functions_preserved() {
    assert_eq!(eval_env("abs(-7)").0.unwrap(), ScriptValue::Int(7));
    assert_eq!(eval_env("min(3, 5)").0.unwrap(), ScriptValue::Int(3));
    assert_eq!(eval_env("max(3, 5.0)").0.unwrap(), ScriptValue::Double(5.0));
    assert_eq!(eval_env("int(3.9)").0.unwrap(), ScriptValue::Int(3));
    assert_eq!(eval_env("double(2)").0.unwrap(), ScriptValue::Double(2.0));
    assert_eq!(
        eval_env("string(42)").0.unwrap(),
        ScriptValue::String("42".into())
    );
}

struct FnEnv(MemoryEnv);

impl ScriptEnv for FnEnv {
    fn get(&self, name: &str) -> Result<Option<ScriptValue>, ScriptError> {
        self.0.get(name)
    }

    fn set(&mut self, name: &str, value: &ScriptValue) -> Result<(), ScriptError> {
        self.0.set(name, value)
    }

    fn call_function(
        &mut self,
        name: &str,
        args: &[ScriptValue],
    ) -> Option<Result<ScriptValue, ScriptError>> {
        match name {
            "double_it" => Some(match args {
                [ScriptValue::Int(value)] => Ok(ScriptValue::Int(value * 2)),
                _ => Err(ScriptError::Eval("double_it expects one integer".into())),
            }),
            "abs" => Some(Ok(ScriptValue::Int(-1))),
            _ => None,
        }
    }
}

#[test]
fn rhai_calls_custom_env_and_builtin_functions() {
    let mut env = FnEnv(MemoryEnv::default());
    assert_eq!(
        eval_script("double_it(21)", &mut env).unwrap(),
        ScriptValue::Int(42)
    );
    assert_eq!(
        eval_script("abs(-3)", &mut env).unwrap(),
        ScriptValue::Int(3)
    );
    assert!(eval_script("missing(1)", &mut env).is_err());
}

#[test]
fn blackboard_env_syncs_rhai_variables_and_changes() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("x"), 4).unwrap();
    let mut env = BlackboardEnv::new(&mut bb);
    let value = eval_script("x += 1; let label = \"n=\" + x; label", &mut env).unwrap();
    assert_eq!(value, ScriptValue::String("n=5".into()));
    let changes = env.take_changes();
    drop(env);
    assert_eq!(bb.get(&Key::<i32>::new("x")).unwrap(), Some(5));
    assert_eq!(
        bb.get(&Key::<String>::new("label")).unwrap(),
        Some("n=5".into())
    );
    assert_eq!(changes.len(), 2);
}

#[test]
fn enums_are_available_as_script_variables() {
    let enums = ScriptEnums::new().with_enum("RED", 1).with_enum("BLUE", 3);
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("color"), 0).unwrap();
    let mut env = BlackboardEnv::with_enums(&mut bb, &enums);
    let value = eval_script("color = BLUE; color", &mut env).unwrap();
    assert_eq!(value, ScriptValue::Int(3));
}

#[test]
fn rhai_failures_and_limits_are_reported() {
    assert!(matches!(
        Script::parse("let = 1;"),
        Err(ScriptError::Parse(_))
    ));
    let source = format!("let x = 1; while true {{ x += 1; }} x");
    let mut env = MemoryEnv::default();
    let err = Script::parse(&source).unwrap().eval(&mut env).unwrap_err();
    assert!(matches!(err, ScriptError::Eval(_)), "{err:?}");
    assert!(validate_script("let x = 1; x + 2").is_ok());
}
