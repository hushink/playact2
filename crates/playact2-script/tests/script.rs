use std::collections::HashMap;

use playact2::{Blackboard, Key};
use playact2_script::{
    BlackboardEnv, Script, ScriptEnv, ScriptError, ScriptValue, eval_script, parse_script,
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

fn eval_with_env(source: &str) -> (Result<ScriptValue, ScriptError>, MemoryEnv) {
    let mut env = MemoryEnv::default();
    let result = Script::parse(source).and_then(|script| script.eval(&mut env));
    (result, env)
}

fn eval(source: &str) -> ScriptValue {
    eval_with_env(source).0.expect("script should evaluate")
}

fn eval_err(source: &str) -> ScriptError {
    let mut env = MemoryEnv::default();
    match Script::parse(source).and_then(|script| script.eval(&mut env)) {
        Ok(value) => panic!("expected error for `{source}`, got {value:?}"),
        Err(error) => error,
    }
}

#[test]
fn literal_integers_decimals_hex_and_exponents() {
    assert_eq!(eval("42"), ScriptValue::Int(42));
    assert_eq!(eval("0X100"), ScriptValue::Int(256));
    assert_eq!(eval("0x10"), ScriptValue::Int(16));
    assert_eq!(eval("3.14"), ScriptValue::Double(3.14));
    assert_eq!(eval("1.5e-3"), ScriptValue::Double(0.0015));
    assert_eq!(eval("3e2"), ScriptValue::Double(300.0));
}

#[test]
fn literal_booleans_and_strings() {
    assert_eq!(eval("true"), ScriptValue::Int(1));
    assert_eq!(eval("false"), ScriptValue::Int(0));
    assert_eq!(eval("'hello'"), ScriptValue::String("hello".into()));
    assert_eq!(
        eval("\"it's ready\""),
        ScriptValue::String("it's ready".into())
    );
    assert_eq!(
        eval("'say \"hello\"'"),
        ScriptValue::String("say \"hello\"".into())
    );
}

#[test]
fn invalid_literals_are_parse_errors() {
    assert!(matches!(Script::parse("65."), Err(ScriptError::Parse(_))));
    assert!(matches!(Script::parse("3foo"), Err(ScriptError::Parse(_))));
    assert!(matches!(Script::parse("1.2.3"), Err(ScriptError::Parse(_))));
    assert!(matches!(
        Script::parse("'unterminated"),
        Err(ScriptError::Parse(_))
    ));
    assert!(matches!(
        Script::parse("\"mismatch'"),
        Err(ScriptError::Parse(_))
    ));
    assert!(matches!(Script::parse("$bad"), Err(ScriptError::Parse(_))));
    assert!(matches!(Script::parse(""), Err(ScriptError::Parse(_))));
    assert!(matches!(
        Script::parse("   ;  "),
        Err(ScriptError::Parse(_))
    ));
    assert!(matches!(
        Script::parse("0X100g"),
        Err(ScriptError::Parse(_))
    ));
    assert!(matches!(
        Script::parse("9223372036854775808"),
        Err(ScriptError::Parse(_))
    ));
}

#[test]
fn statements_assignments_and_environment_updates() {
    let (result, env) = eval_with_env("x := 3; y := 5; x + y");
    assert_eq!(result.unwrap(), ScriptValue::Int(8));
    assert_eq!(env.vars["x"], ScriptValue::Int(3));
    assert_eq!(env.vars["y"], ScriptValue::Int(5));

    let (result, env) = eval_with_env("x := 3; x += 1; x -= 2; x *= 5");
    assert_eq!(result.unwrap(), ScriptValue::Int(10));
    assert_eq!(env.vars["x"], ScriptValue::Int(10));

    let (result, env) = eval_with_env("x := 3; x = 7; x");
    assert_eq!(result.unwrap(), ScriptValue::Int(7));
    assert_eq!(env.vars["x"], ScriptValue::Int(7));

    let (result, env) = eval_with_env("x := 3.0; x /= 2; x");
    assert_eq!(result.unwrap(), ScriptValue::Double(1.5));
    assert_eq!(env.vars["x"], ScriptValue::Double(1.5));
    assert!(matches!(
        Script::parse("3.0 = 2.0"),
        Err(ScriptError::Parse(_))
    ));
    assert!(matches!(
        Script::parse("'hello' = 'world'"),
        Err(ScriptError::Parse(_))
    ));
}

#[test]
fn assignment_requires_existing_variable_and_type_immutability() {
    let err = eval_err("new_var = 69");
    assert!(matches!(err, ScriptError::Eval(_)));
    assert!(err.to_string().contains("new_var"));

    let err = eval_err("x := 3; x = 'hello'");
    assert!(matches!(err, ScriptError::Eval(_)));

    let err = eval_err("x := 3; x += 1.5");
    assert!(matches!(err, ScriptError::Eval(_)));

    let err = eval_err("x += 1");
    assert!(matches!(err, ScriptError::Eval(_)));

    let err = eval_err("x");
    assert!(matches!(err, ScriptError::Eval(_)));
    assert!(err.to_string().contains("x"));
}

#[test]
fn arithmetic_operators_and_precedence() {
    assert_eq!(eval("2 + 3"), ScriptValue::Int(5));
    assert_eq!(eval("7 - 2"), ScriptValue::Int(5));
    assert_eq!(eval("4 * 5"), ScriptValue::Int(20));
    assert_eq!(eval("7 / 2"), ScriptValue::Double(3.5));
    assert_eq!(eval("7 % 3"), ScriptValue::Int(1));
    assert_eq!(eval("2 + 3 * 4"), ScriptValue::Int(14));
    assert_eq!(eval("(2 + 3) * 4"), ScriptValue::Int(20));
    assert_eq!(eval("10 - 3 - 2"), ScriptValue::Int(5));
    assert_eq!(eval("-3 + 5"), ScriptValue::Int(2));
    assert_eq!(eval("1 + 2.5"), ScriptValue::Double(3.5));
}

#[test]
fn arithmetic_coerces_numeric_strings_but_rejects_non_numeric_ones() {
    assert_eq!(eval("'42' + 1"), ScriptValue::Int(43));
    assert_eq!(eval("'3' * '4'"), ScriptValue::Int(12));
    assert_eq!(eval("'2.5' + 1"), ScriptValue::Double(3.5));
    assert_eq!(eval("x := '10'; x - 4"), ScriptValue::Int(6));

    let err = eval_err("x := 'true'; x + 1");
    assert!(matches!(err, ScriptError::Eval(_)));
    assert!(matches!(eval_err("'hello' + 1"), ScriptError::Eval(_)));
    assert!(matches!(eval_err("' 42' + 1"), ScriptError::Eval(_)));
}

#[test]
fn string_plus_concatenates_and_overflow_is_reported() {
    assert_eq!(
        eval("'hello' + ' ' + 'world'"),
        ScriptValue::String("hello world".into())
    );
    let err = eval_err("9223372036854775807 + 1");
    assert!(matches!(err, ScriptError::Eval(_)));
}

#[test]
fn bitwise_operators_require_integers() {
    assert_eq!(eval("5 & 3"), ScriptValue::Int(1));
    assert_eq!(eval("5 | 2"), ScriptValue::Int(7));
    assert_eq!(eval("5 ^ 1"), ScriptValue::Int(4));
    assert!(matches!(eval_err("5.0 & 3"), ScriptError::Eval(_)));
    assert!(matches!(eval_err("x := '5'; x & 3"), ScriptError::Eval(_)));
}

#[test]
fn comparison_operators_for_numbers_and_strings() {
    assert_eq!(eval("1 < 2"), ScriptValue::Int(1));
    assert_eq!(eval("2 <= 2"), ScriptValue::Int(1));
    assert_eq!(eval("3 > 4"), ScriptValue::Int(0));
    assert_eq!(eval("3 >= 3"), ScriptValue::Int(1));
    assert_eq!(eval("2 == 2"), ScriptValue::Int(1));
    assert_eq!(eval("2 != 2"), ScriptValue::Int(0));
    assert_eq!(eval("1 == 1.0"), ScriptValue::Int(1));

    assert_eq!(eval("'a' < 'b'"), ScriptValue::Int(1));
    assert_eq!(eval("'hello' == 'hello'"), ScriptValue::Int(1));
    assert_eq!(eval("'a' != 'b'"), ScriptValue::Int(1));
    assert_eq!(eval("x := '3'; x == 3"), ScriptValue::Int(1));
    assert_eq!(eval("'3' == 3"), ScriptValue::Int(1));
    assert_eq!(eval("'10' > '9'"), ScriptValue::Int(1));
    assert_eq!(eval("'hello' == 3"), ScriptValue::Int(0));
    assert!(matches!(eval_err("'hello' < 3"), ScriptError::Eval(_)));
}

#[test]
fn logical_operators_truthiness_short_circuit_and_ternary() {
    assert_eq!(eval("true && false"), ScriptValue::Int(0));
    assert_eq!(eval("true || false"), ScriptValue::Int(1));
    assert_eq!(eval("!false"), ScriptValue::Int(1));
    assert_eq!(eval("!0"), ScriptValue::Int(1));
    assert_eq!(eval("!1"), ScriptValue::Int(0));
    assert_eq!(eval("!true"), ScriptValue::Int(0));
    assert_eq!(eval("!0.0"), ScriptValue::Int(1));
    assert_eq!(eval("!2.5"), ScriptValue::Int(0));
    assert_eq!(eval("!''"), ScriptValue::Int(1));
    assert_eq!(eval("!'x'"), ScriptValue::Int(0));

    let (result, env) = eval_with_env("false && (x := 1) == 1");
    assert_eq!(result.unwrap(), ScriptValue::Int(0));
    assert!(!env.vars.contains_key("x"));
    let (result, env) = eval_with_env("true || (x := 1) == 1");
    assert_eq!(result.unwrap(), ScriptValue::Int(1));
    assert!(!env.vars.contains_key("x"));

    assert_eq!(
        eval("2 > 1 ? 'big' : 'small'"),
        ScriptValue::String("big".into())
    );
    assert_eq!(eval("false ? 1 : 2"), ScriptValue::Int(2));
    assert_eq!(
        eval("x := 2; x == 1 ? 'one' : x == 2 ? 'two' : 'other'"),
        ScriptValue::String("two".into())
    );
}

#[test]
fn concat_operator_formats_values() {
    assert_eq!(
        eval("'single'..\"double\""),
        ScriptValue::String("singledouble".into())
    );
    assert_eq!(eval("'v' .. 1.5"), ScriptValue::String("v1.5".into()));
    assert_eq!(eval("'x' .. 0.1"), ScriptValue::String("x0.1".into()));
    assert_eq!(
        eval("'x' .. (1 / 3)"),
        ScriptValue::String("x0.3333333333333333".into())
    );
    assert_eq!(eval("'n' .. -3"), ScriptValue::String("n-3".into()));
    assert_eq!(
        eval("'z' .. (0.0 * -1.0)"),
        ScriptValue::String("z0".into())
    );
    assert_eq!(eval("1 .. 2"), ScriptValue::String("12".into()));
    assert_eq!(
        eval("'count: ' .. (3 * 2)"),
        ScriptValue::String("count: 6".into())
    );
    assert_eq!(eval("'v' .. 1 + 1"), ScriptValue::String("v2".into()));
    assert_eq!(eval("'a' .. 1 == 'a1'"), ScriptValue::Int(1));
    assert_eq!(eval("'' .. (0.0 / 0.0)"), ScriptValue::String("nan".into()));
    assert_eq!(eval("'' .. (1.0 / 0.0)"), ScriptValue::String("inf".into()));
    assert_eq!(
        eval("'' .. (-1.0 / 0.0)"),
        ScriptValue::String("-inf".into())
    );
}

#[test]
fn depth_and_operator_limits_are_enforced() {
    let accepted = format!("1{}", " + 1".repeat(200));
    assert_eq!(eval(&accepted), ScriptValue::Int(201));

    let too_long = format!("1{}", " + 1".repeat(300));
    assert!(matches!(
        Script::parse(&too_long),
        Err(ScriptError::Parse(_))
    ));

    let deep_unary = format!("{}0", "!".repeat(20_000));
    assert!(matches!(
        Script::parse(&deep_unary),
        Err(ScriptError::Parse(_))
    ));

    let deep_parens = format!("{}1{}", "(".repeat(20_000), ")".repeat(20_000));
    assert!(matches!(
        Script::parse(&deep_parens),
        Err(ScriptError::Parse(_))
    ));
}

#[test]
fn top_level_helpers_and_value_methods() {
    validate_script("x := 1; x + 1").unwrap();
    assert!(validate_script("x := ").is_err());

    let script = parse_script("2 * 3").unwrap();
    let mut env = MemoryEnv::default();
    assert_eq!(script.eval(&mut env).unwrap(), ScriptValue::Int(6));

    let mut env = MemoryEnv::default();
    assert_eq!(
        eval_script("a := 1.5; a", &mut env).unwrap(),
        ScriptValue::Double(1.5)
    );

    let value = ScriptValue::String("ok".into());
    assert_eq!(value.type_name(), "string");
    assert_eq!(value.as_str(), Some("ok"));
    assert!(value.truthy());
    assert_eq!(ScriptValue::Int(1).as_i64(), Some(1));
    assert_eq!(ScriptValue::Double(2.5).as_f64(), Some(2.5));
    assert_eq!(ScriptValue::Int(2).as_f64(), Some(2.0));
    assert_eq!(ScriptValue::Int(2).type_name(), "int");
}

#[test]
fn blackboard_env_reads_and_preserves_native_primitive_types() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("count"), 10).unwrap();

    let mut env = BlackboardEnv::new(&mut bb);
    let value = eval_script("count += 5; count", &mut env).unwrap();
    assert_eq!(value, ScriptValue::Int(15));
    assert_eq!(bb.get(&Key::<i32>::new("count")).unwrap(), Some(15));

    let mut env = BlackboardEnv::new(&mut bb);
    let value = eval_script("x := count + 0.5", &mut env).unwrap();
    assert_eq!(value, ScriptValue::Double(15.5));
    assert_eq!(bb.get(&Key::<f64>::new("x")).unwrap(), Some(15.5));
}

#[test]
fn blackboard_env_creates_typed_entries_and_handles_bool_and_string() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<bool>::new("flag"), true).unwrap();

    {
        let mut env = BlackboardEnv::new(&mut bb);
        eval_script("msg := 'hi'; total := 7; flag = false", &mut env).unwrap();
    }

    assert_eq!(
        bb.get(&Key::<String>::new("msg")).unwrap(),
        Some("hi".into())
    );
    assert_eq!(bb.get(&Key::<i64>::new("total")).unwrap(), Some(7));
    assert_eq!(bb.get(&Key::<bool>::new("flag")).unwrap(), Some(false));

    let mut env = BlackboardEnv::new(&mut bb);
    assert_eq!(
        eval_script("flag == 0", &mut env).unwrap(),
        ScriptValue::Int(1)
    );
}

#[test]
fn blackboard_env_reports_type_mismatch_unknown_custom_and_range_errors() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("count"), 10).unwrap();
    bb.set(&Key::<u8>::new("small"), 250).unwrap();
    bb.set(&Key::<Vec<i32>>::new("custom"), vec![1, 2]).unwrap();

    {
        let mut env = BlackboardEnv::new(&mut bb);
        assert!(eval_script("count = 'oops'", &mut env).is_err());
        assert!(eval_script("count = 2.5", &mut env).is_err());
        assert!(eval_script("missing = 1", &mut env).is_err());
        assert!(eval_script("missing + 1", &mut env).is_err());
        assert!(eval_script("small += 10", &mut env).is_err());
        let err = eval_script("custom + 1", &mut env).unwrap_err();
        assert!(err.to_string().contains("unsupported"));
        assert!(eval_script("custom := 1", &mut env).is_err());
    }
    assert_eq!(bb.get(&Key::<i32>::new("count")).unwrap(), Some(10));
    assert_eq!(bb.get(&Key::<u8>::new("small")).unwrap(), Some(250));
}
