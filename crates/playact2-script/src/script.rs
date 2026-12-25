//! Rhai-backed script engine with playact2 `ScriptEnv` variable/function integration.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::OnceLock;

use rhai::debugger::{BreakPoint, DebuggerCommand, DebuggerEvent};
use rhai::{
    AST, Dynamic, Engine, EvalAltResult, ImmutableString, OptimizationLevel, Position, Scope,
};

use crate::env::ScriptEnv;
use crate::error::ScriptError;
use crate::value::ScriptValue;

const MAX_SOURCE_BYTES: usize = 256 * 1024;
const MAX_STRING_BYTES: usize = 64 * 1024;
const MAX_OPERATIONS: u64 = 10_000;
const MAX_EXPR_DEPTH: usize = 64;
const MAX_FUNCTION_EXPR_DEPTH: usize = 32;
const MAX_CALL_LEVELS: usize = 32;
const MAX_VARIABLES: usize = 256;
const MAX_FUNCTIONS: usize = 64;
const MAX_MODULES: usize = 0;
const MAX_ARRAY_SIZE: usize = 4096;
const MAX_MAP_SIZE: usize = 4096;

const KEYWORDS: &[&str] = &[
    "let",
    "const",
    "if",
    "else",
    "switch",
    "do",
    "while",
    "until",
    "loop",
    "for",
    "in",
    "continue",
    "break",
    "return",
    "throw",
    "try",
    "catch",
    "fn",
    "private",
    "true",
    "false",
    "this",
    "import",
    "export",
    "as",
    "is_shared",
    "call",
    "eval",
    "print",
    "debug",
    "type_of",
];

/// Parsed Rhai script (can be evaluated repeatedly).
#[derive(Clone)]
pub struct Script {
    ast: AST,
    identifiers: Vec<String>,
    line_count: usize,
}

impl fmt::Debug for Script {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Script")
            .field("identifiers", &self.identifiers)
            .finish()
    }
}

impl Script {
    /// Compiles Rhai script source.
    pub fn parse(source: &str) -> Result<Self, ScriptError> {
        if source.len() > MAX_SOURCE_BYTES {
            return Err(ScriptError::parse(format!(
                "script source exceeds size limit ({MAX_SOURCE_BYTES} bytes)"
            )));
        }
        if source.trim().is_empty() {
            return Err(ScriptError::parse("empty script"));
        }
        check_unclosed_block_comment(source)?;
        // Upstream scripts address the root blackboard with `@key`; playact2 has a single shared
        // blackboard (the root), so `@key` and `key` are the same variable. Rhai reserves `@` as a
        // symbol, so strip the prefix from identifier tokens before compiling.
        let rewritten = rewrite_at_identifiers(source);
        let source = rewritten.as_str();
        let line_count = source.lines().count().max(1);
        let ast = engine()
            .compile(source)
            .map_err(|error| ScriptError::parse(error.to_string()))?;
        Ok(Self {
            ast,
            identifiers: scan_identifiers(source),
            line_count,
        })
    }

    /// Executes the script in the variable/function environment and returns the script's value.
    pub fn eval(&self, env: &mut dyn ScriptEnv) -> Result<ScriptValue, ScriptError> {
        let _guard = EnvGuard::push(env);
        let _lines = LineCountGuard::push(self.line_count);

        let mut scope = Scope::new();
        let mut initial = HashMap::new();
        for name in &self.identifiers {
            match env.get(name) {
                Ok(Some(value)) => {
                    scope.push_dynamic(name.as_str(), script_value_to_dynamic(&value));
                    initial.insert(name.clone(), value);
                }
                Ok(None) => {
                    if let Some(enum_value) = env.get_enum(name) {
                        scope.push_dynamic(name.as_str(), Dynamic::from(enum_value));
                        initial.insert(name.clone(), ScriptValue::Int(enum_value));
                    }
                }
                Err(_) => {
                    // Resolved lazily by the `on_var` callback when actually read.
                }
            }
        }

        let result = engine().eval_ast_with_scope::<Dynamic>(&mut scope, &self.ast);
        let sync_error = sync_scope(env, &scope, &initial).err();
        match result {
            Ok(value) => {
                if let Some(error) = sync_error {
                    return Err(error);
                }
                dynamic_to_script_value(&value)
            }
            Err(error) => Err(map_rhai_error(error)),
        }
    }
}

fn sync_scope(
    env: &mut dyn ScriptEnv,
    scope: &Scope,
    initial: &HashMap<String, ScriptValue>,
) -> Result<(), ScriptError> {
    let entries: Vec<(String, Dynamic)> = scope
        .iter()
        .map(|(name, _constant, value)| (name.to_string(), value))
        .collect();
    let mut last_index = HashMap::with_capacity(entries.len());
    for (index, (name, _)) in entries.iter().enumerate() {
        last_index.insert(name.clone(), index);
    }
    let mut final_values = Vec::new();
    for (index, (name, value)) in entries.into_iter().enumerate() {
        if last_index.get(&name) != Some(&index) {
            continue;
        }
        final_values.push((name, dynamic_to_script_value(&value)?));
    }
    for (name, value) in final_values {
        if initial.get(&name) == Some(&value) {
            continue;
        }
        env.set(&name, &value)?;
    }
    Ok(())
}

/// Parses and validates a script (without executing it).
pub fn validate_script(source: &str) -> Result<(), ScriptError> {
    Script::parse(source).map(|_| ())
}

/// Parses and evaluates a script.
pub fn eval_script(source: &str, env: &mut dyn ScriptEnv) -> Result<ScriptValue, ScriptError> {
    Script::parse(source)?.eval(env)
}

/// Strips the upstream root-blackboard prefix `@` from identifiers (`@key` -> `key`) while leaving
/// string/char literals and comments untouched. Malformed `@` uses are left for Rhai to reject.
fn rewrite_at_identifiers(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    let mut i = 0usize;
    let mut prev_is_ident = false;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() {
                let c = chars[i];
                out.push(c);
                i += 1;
                if c == '\n' {
                    break;
                }
            }
            prev_is_ident = false;
            continue;
        }
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            out.push('/');
            out.push('*');
            i += 2;
            let mut depth = 1usize;
            while i < chars.len() && depth > 0 {
                if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
                    depth += 1;
                    out.push('/');
                    out.push('*');
                    i += 2;
                } else if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
                    depth -= 1;
                    out.push('*');
                    out.push('/');
                    i += 2;
                } else {
                    out.push(chars[i]);
                    i += 1;
                }
            }
            prev_is_ident = false;
            continue;
        }
        if ch == '"' || ch == '\'' || ch == '`' {
            let quote = ch;
            out.push(ch);
            i += 1;
            while i < chars.len() {
                let c = chars[i];
                out.push(c);
                i += 1;
                if c == '\\' {
                    if i < chars.len() {
                        out.push(chars[i]);
                        i += 1;
                    }
                    continue;
                }
                if c == quote {
                    break;
                }
            }
            prev_is_ident = false;
            continue;
        }
        if ch == '@'
            && !prev_is_ident
            && i + 1 < chars.len()
            && (chars[i + 1].is_alphabetic() || chars[i + 1] == '_')
        {
            i += 1;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                out.push(chars[i]);
                i += 1;
            }
            prev_is_ident = true;
            continue;
        }
        out.push(ch);
        prev_is_ident = ch.is_alphanumeric() || ch == '_';
        i += 1;
    }
    out
}

// ---------------------------------------------------------------------------
// Rhai engine configuration
// ---------------------------------------------------------------------------

fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(build_engine)
}

fn build_engine() -> Engine {
    let mut engine = Engine::new();
    engine.set_optimization_level(OptimizationLevel::None);
    engine.set_max_operations(MAX_OPERATIONS);
    engine.set_max_expr_depths(MAX_EXPR_DEPTH, MAX_FUNCTION_EXPR_DEPTH);
    engine.set_max_call_levels(MAX_CALL_LEVELS);
    engine.set_max_variables(MAX_VARIABLES);
    engine.set_max_functions(MAX_FUNCTIONS);
    engine.set_max_modules(MAX_MODULES);
    engine.set_max_string_size(MAX_STRING_BYTES);
    engine.set_max_array_size(MAX_ARRAY_SIZE);
    engine.set_max_map_size(MAX_MAP_SIZE);

    engine.register_fn(
        "abs",
        |value: Dynamic| -> Result<Dynamic, Box<EvalAltResult>> {
            let value = dynamic_to_script_value(&value).map_err(script_error_to_rhai)?;
            builtin_abs(value)
                .map(|value| script_value_to_dynamic(&value))
                .map_err(script_error_to_rhai)
        },
    );
    engine.register_fn(
        "min",
        |left: Dynamic, right: Dynamic| -> Result<Dynamic, Box<EvalAltResult>> {
            let left = dynamic_to_script_value(&left).map_err(script_error_to_rhai)?;
            let right = dynamic_to_script_value(&right).map_err(script_error_to_rhai)?;
            builtin_min_max(true, left, right)
                .map(|value| script_value_to_dynamic(&value))
                .map_err(script_error_to_rhai)
        },
    );
    engine.register_fn(
        "max",
        |left: Dynamic, right: Dynamic| -> Result<Dynamic, Box<EvalAltResult>> {
            let left = dynamic_to_script_value(&left).map_err(script_error_to_rhai)?;
            let right = dynamic_to_script_value(&right).map_err(script_error_to_rhai)?;
            builtin_min_max(false, left, right)
                .map(|value| script_value_to_dynamic(&value))
                .map_err(script_error_to_rhai)
        },
    );
    engine.register_fn(
        "int",
        |value: Dynamic| -> Result<Dynamic, Box<EvalAltResult>> {
            let value = dynamic_to_script_value(&value).map_err(script_error_to_rhai)?;
            convert_to_int(&value)
                .map(Dynamic::from)
                .map_err(script_error_to_rhai)
        },
    );
    // Exact overloads take precedence over Rhai standard package helpers such as float `int()`
    // (which truncates to float) or `double()`/`string()`.
    engine.register_fn("int", |value: i64| -> Result<Dynamic, Box<EvalAltResult>> {
        convert_to_int(&ScriptValue::Int(value))
            .map(Dynamic::from)
            .map_err(script_error_to_rhai)
    });
    engine.register_fn("int", |value: f64| -> Result<Dynamic, Box<EvalAltResult>> {
        convert_to_int(&ScriptValue::Double(value))
            .map(Dynamic::from)
            .map_err(script_error_to_rhai)
    });
    engine.register_fn(
        "int",
        |value: ImmutableString| -> Result<Dynamic, Box<EvalAltResult>> {
            convert_to_int(&ScriptValue::String(value.to_string()))
                .map(Dynamic::from)
                .map_err(script_error_to_rhai)
        },
    );
    engine.register_fn(
        "double",
        |value: Dynamic| -> Result<Dynamic, Box<EvalAltResult>> {
            let value = dynamic_to_script_value(&value).map_err(script_error_to_rhai)?;
            convert_to_double(&value)
                .map(Dynamic::from)
                .map_err(script_error_to_rhai)
        },
    );
    engine.register_fn(
        "double",
        |value: i64| -> Result<Dynamic, Box<EvalAltResult>> {
            convert_to_double(&ScriptValue::Int(value))
                .map(Dynamic::from)
                .map_err(script_error_to_rhai)
        },
    );
    engine.register_fn(
        "double",
        |value: f64| -> Result<Dynamic, Box<EvalAltResult>> {
            convert_to_double(&ScriptValue::Double(value))
                .map(Dynamic::from)
                .map_err(script_error_to_rhai)
        },
    );
    engine.register_fn(
        "double",
        |value: ImmutableString| -> Result<Dynamic, Box<EvalAltResult>> {
            convert_to_double(&ScriptValue::String(value.to_string()))
                .map(Dynamic::from)
                .map_err(script_error_to_rhai)
        },
    );
    engine.register_fn(
        "string",
        |value: Dynamic| -> Result<Dynamic, Box<EvalAltResult>> {
            let value = dynamic_to_script_value(&value).map_err(script_error_to_rhai)?;
            Ok(Dynamic::from(format_value(&value)))
        },
    );

    #[allow(deprecated)]
    engine.on_var(|name, _index, mut context| {
        if context.scope_mut().contains(name) {
            return Ok(None);
        }
        let resolved = with_env(|env| match env.get(name) {
            Ok(Some(value)) => Ok(Some(script_value_to_dynamic(&value))),
            Ok(None) => Ok(env.get_enum(name).map(Dynamic::from)),
            Err(error) => Err(error),
        });
        match resolved {
            Some(Ok(value)) => Ok(value),
            Some(Err(error)) => Err(script_error_to_rhai(error)),
            None => Ok(None),
        }
    });

    #[allow(deprecated)]
    engine.on_missing_function(|name, args, is_method_call, _context| {
        if is_method_call {
            return Ok(None);
        }
        let mut script_args = Vec::with_capacity(args.len());
        for arg in args.iter() {
            script_args.push(dynamic_to_script_value(arg).map_err(script_error_to_rhai)?);
        }
        let called = with_env(|env| env.call_function(name, &script_args));
        match called {
            Some(Some(Ok(value))) => Ok(Some(script_value_to_dynamic(&value))),
            Some(Some(Err(error))) => Err(script_error_to_rhai(error)),
            _ => Ok(None),
        }
    });

    #[allow(deprecated)]
    engine.register_debugger(
        |_engine, mut dbg| {
            let line_count = current_script_lines().min(u16::MAX as usize);
            for line in 1..=line_count {
                dbg.break_points_mut().push(BreakPoint::AtPosition {
                    source: None,
                    pos: Position::new(line as u16, 0),
                    enabled: true,
                });
            }
            dbg
        },
        |_context, event, _node, _source, pos| {
            if matches!(event, DebuggerEvent::BreakPoint(_))
                && let Some(line) = pos.line()
            {
                let column = pos.position().map(|position| position.saturating_sub(1));
                if let Some(Err(error)) = with_env(|env| env.script_breakpoint(line, column)) {
                    return Err(Box::new(EvalAltResult::ErrorRuntime(
                        Dynamic::from(error.to_string()),
                        pos,
                    )));
                }
            }
            Ok(DebuggerCommand::Continue)
        },
    );

    engine
}

thread_local! {
    static SCRIPT_LINE_STACK: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

fn current_script_lines() -> usize {
    SCRIPT_LINE_STACK.with(|stack| stack.borrow().last().copied().unwrap_or(0))
}

struct LineCountGuard;

impl LineCountGuard {
    fn push(lines: usize) -> Self {
        SCRIPT_LINE_STACK.with(|stack| stack.borrow_mut().push(lines));
        Self
    }
}

impl Drop for LineCountGuard {
    fn drop(&mut self) {
        SCRIPT_LINE_STACK.with(|stack| {
            stack.borrow_mut().pop();
        });
    }
}

// ---------------------------------------------------------------------------
// ScriptEnv bridge (thread-local current environment for Rhai callbacks)
// ---------------------------------------------------------------------------

thread_local! {
    static ENV_STACK: RefCell<Vec<*mut (dyn ScriptEnv + 'static)>> = const { RefCell::new(Vec::new()) };
}

struct EnvGuard;

impl EnvGuard {
    fn push(env: &mut dyn ScriptEnv) -> Self {
        let raw = env as *mut dyn ScriptEnv;
        // SAFETY: the pointer is only stored and dereferenced during synchronous
        // evaluation on this thread while `EnvGuard` is alive.
        let raw: *mut (dyn ScriptEnv + 'static) = unsafe { std::mem::transmute(raw) };
        ENV_STACK.with(|stack| stack.borrow_mut().push(raw));
        Self
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        ENV_STACK.with(|stack| {
            stack.borrow_mut().pop();
        });
    }
}

fn with_env<R>(f: impl FnOnce(&mut dyn ScriptEnv) -> R) -> Option<R> {
    let raw = ENV_STACK.with(|stack| stack.borrow().last().copied())?;
    // SAFETY: `raw` was pushed by `EnvGuard` in this thread and stays valid until it is dropped.
    let env: &mut dyn ScriptEnv = unsafe { &mut *raw };
    Some(f(env))
}

// ---------------------------------------------------------------------------
// Value conversion and errors
// ---------------------------------------------------------------------------

fn script_value_to_dynamic(value: &ScriptValue) -> Dynamic {
    match value {
        ScriptValue::Int(value) => Dynamic::from(*value),
        ScriptValue::Double(value) => Dynamic::from(*value),
        ScriptValue::String(value) => Dynamic::from(value.clone()),
    }
}

fn dynamic_to_script_value(value: &Dynamic) -> Result<ScriptValue, ScriptError> {
    if value.is_int() {
        return value
            .as_int()
            .map(ScriptValue::Int)
            .map_err(ScriptError::eval);
    }
    if value.is_float() {
        return value
            .as_float()
            .map(ScriptValue::Double)
            .map_err(ScriptError::eval);
    }
    if value.is_string() {
        let text = value.as_immutable_string_ref().map_err(ScriptError::eval)?;
        return Ok(ScriptValue::String(text.as_str().to_string()));
    }
    if value.is_bool() {
        return value
            .as_bool()
            .map(|value| ScriptValue::Int(i64::from(value)))
            .map_err(ScriptError::eval);
    }
    if value.is_unit() {
        return Ok(ScriptValue::Int(0));
    }
    if value.is_char() {
        return value
            .as_char()
            .map(|value| ScriptValue::String(value.to_string()))
            .map_err(ScriptError::eval);
    }
    Err(ScriptError::eval(format!(
        "unsupported script value type '{}'",
        value.type_name()
    )))
}

fn script_error_to_rhai(error: ScriptError) -> Box<EvalAltResult> {
    let message = match error {
        ScriptError::Parse(message) | ScriptError::Eval(message) => message,
    };
    Box::new(EvalAltResult::ErrorRuntime(
        Dynamic::from(message),
        Position::NONE,
    ))
}

fn runtime_error_message(error: &EvalAltResult) -> Option<String> {
    match error {
        EvalAltResult::ErrorRuntime(value, _) if value.is_string() => value
            .as_immutable_string_ref()
            .ok()
            .map(|text| text.as_str().to_string()),
        EvalAltResult::ErrorInFunctionCall(_, _, inner, _) => runtime_error_message(inner),
        _ => None,
    }
}

fn map_rhai_error(error: Box<EvalAltResult>) -> ScriptError {
    if let Some(message) = runtime_error_message(&error) {
        return ScriptError::eval(message);
    }
    ScriptError::eval(error.to_string())
}

// ---------------------------------------------------------------------------
// Built-in functions (same semantics as the previous playact2 script dialect)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
enum Num {
    Int(i64),
    Double(f64),
}

impl Num {
    fn as_f64(self) -> f64 {
        match self {
            Num::Int(value) => value as f64,
            Num::Double(value) => value,
        }
    }
}

fn to_num(value: &ScriptValue) -> Result<Num, ScriptError> {
    match value {
        ScriptValue::Int(value) => Ok(Num::Int(*value)),
        ScriptValue::Double(value) => Ok(Num::Double(*value)),
        ScriptValue::String(text) => {
            if let Ok(int) = text.parse::<i64>() {
                return Ok(Num::Int(int));
            }
            if let Ok(float) = text.parse::<f64>() {
                return Ok(Num::Double(float));
            }
            Err(ScriptError::eval(format!(
                "cannot convert string '{text}' to a number"
            )))
        }
    }
}

fn builtin_abs(value: ScriptValue) -> Result<ScriptValue, ScriptError> {
    match to_num(&value)? {
        Num::Int(value) => value
            .checked_abs()
            .map(ScriptValue::Int)
            .ok_or_else(|| ScriptError::eval("integer overflow in abs")),
        Num::Double(value) => Ok(ScriptValue::Double(value.abs())),
    }
}

fn builtin_min_max(
    is_min: bool,
    left: ScriptValue,
    right: ScriptValue,
) -> Result<ScriptValue, ScriptError> {
    match (to_num(&left)?, to_num(&right)?) {
        (Num::Int(a), Num::Int(b)) => {
            Ok(ScriptValue::Int(if is_min { a.min(b) } else { a.max(b) }))
        }
        (a, b) => {
            let x = a.as_f64();
            let y = b.as_f64();
            if x.is_nan() || y.is_nan() {
                return Err(ScriptError::eval("cannot compare NaN values"));
            }
            Ok(ScriptValue::Double(if is_min {
                x.min(y)
            } else {
                x.max(y)
            }))
        }
    }
}

fn double_to_int(value: f64) -> Result<i64, ScriptError> {
    if !value.is_finite() || value < i64::MIN as f64 || value >= 9_223_372_036_854_775_808.0 {
        return Err(ScriptError::eval("cannot convert value to int"));
    }
    Ok(value.trunc() as i64)
}

fn convert_to_int(value: &ScriptValue) -> Result<i64, ScriptError> {
    match value {
        ScriptValue::Int(value) => Ok(*value),
        ScriptValue::Double(value) => double_to_int(*value),
        ScriptValue::String(text) => {
            if let Ok(value) = text.parse::<i64>() {
                Ok(value)
            } else if let Ok(value) = text.parse::<f64>() {
                double_to_int(value)
            } else {
                Err(ScriptError::eval(format!(
                    "cannot convert string '{text}' to int"
                )))
            }
        }
    }
}

fn convert_to_double(value: &ScriptValue) -> Result<f64, ScriptError> {
    match value {
        ScriptValue::Int(value) => Ok(*value as f64),
        ScriptValue::Double(value) => Ok(*value),
        ScriptValue::String(text) => text
            .parse::<f64>()
            .map_err(|_| ScriptError::eval(format!("cannot convert string '{text}' to double"))),
    }
}

fn format_double(value: f64) -> String {
    if value.is_nan() {
        "nan".into()
    } else if value.is_infinite() {
        if value.is_sign_negative() {
            "-inf".into()
        } else {
            "inf".into()
        }
    } else if value == 0.0 {
        "0".into()
    } else {
        let scientific = format!("{value:e}");
        let (mantissa, exponent) = scientific
            .split_once('e')
            .expect("LowerExp always contains an exponent");
        let exponent: i32 = exponent.parse().expect("LowerExp exponent is an integer");
        let negative = mantissa.starts_with('-');
        let digits: String = mantissa
            .trim_start_matches('-')
            .chars()
            .filter(|ch| *ch != '.')
            .collect();
        if !(-4..16).contains(&exponent) {
            let mut out = String::new();
            if negative {
                out.push('-');
            }
            out.push(digits.as_bytes()[0] as char);
            if digits.len() > 1 {
                out.push('.');
                out.push_str(&digits[1..]);
            }
            out.push('e');
            out.push(if exponent < 0 { '-' } else { '+' });
            out.push_str(&format!("{:02}", exponent.unsigned_abs()));
            out
        } else {
            let mut out = String::new();
            if negative {
                out.push('-');
            }
            if exponent >= 0 {
                let int_len = (exponent + 1) as usize;
                if digits.len() <= int_len {
                    out.push_str(&digits);
                    for _ in 0..(int_len - digits.len()) {
                        out.push('0');
                    }
                } else {
                    out.push_str(&digits[..int_len]);
                    out.push('.');
                    out.push_str(&digits[int_len..]);
                }
            } else {
                out.push_str("0.");
                for _ in 0..(-exponent - 1) {
                    out.push('0');
                }
                out.push_str(&digits);
            }
            out
        }
    }
}

fn format_value(value: &ScriptValue) -> String {
    match value {
        ScriptValue::Int(value) => value.to_string(),
        ScriptValue::Double(value) => format_double(*value),
        ScriptValue::String(value) => value.clone(),
    }
}

// ---------------------------------------------------------------------------
// Source identifier scanner (for blackboard/env variable preloading)
// ---------------------------------------------------------------------------

fn check_unclosed_block_comment(source: &str) -> Result<(), ScriptError> {
    let bytes = source.as_bytes();
    let mut index = 0;
    let mut depth = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'"' || byte == b'\'' || byte == b'`' {
            let quote = byte;
            index += 1;
            while index < bytes.len() {
                if bytes[index] == b'\\' {
                    index += 2;
                    continue;
                }
                if bytes[index] == quote {
                    index += 1;
                    break;
                }
                index += 1;
            }
            continue;
        }
        if depth == 0 && byte == b'/' && bytes.get(index + 1) == Some(&b'/') {
            index += 2;
            while index < bytes.len() && bytes[index] != b'\n' {
                index += 1;
            }
            continue;
        }
        if byte == b'/' && bytes.get(index + 1) == Some(&b'*') {
            depth += 1;
            index += 2;
            continue;
        }
        if depth > 0 && byte == b'*' && bytes.get(index + 1) == Some(&b'/') {
            depth -= 1;
            index += 2;
            continue;
        }
        index += 1;
    }
    if depth > 0 {
        return Err(ScriptError::parse("unterminated block comment"));
    }
    Ok(())
}

fn is_ident_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn is_ident_continue(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn next_non_whitespace(bytes: &[u8], mut index: usize) -> Option<u8> {
    while index < bytes.len() && bytes[index].is_ascii_whitespace() {
        index += 1;
    }
    bytes.get(index).copied()
}

fn scan_identifiers(source: &str) -> Vec<String> {
    let bytes = source.as_bytes();
    let mut seen = HashSet::new();
    let mut identifiers = Vec::new();
    let mut prev_significant: Option<u8> = None;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'/' && bytes.get(index + 1) == Some(&b'/') {
            index += 2;
            while index < bytes.len() && bytes[index] != b'\n' {
                index += 1;
            }
            continue;
        }
        if byte == b'/' && bytes.get(index + 1) == Some(&b'*') {
            index += 2;
            let mut depth = 1usize;
            while index < bytes.len() && depth > 0 {
                if bytes[index] == b'/' && bytes.get(index + 1) == Some(&b'*') {
                    depth += 1;
                    index += 2;
                } else if bytes[index] == b'*' && bytes.get(index + 1) == Some(&b'/') {
                    depth -= 1;
                    index += 2;
                } else {
                    index += 1;
                }
            }
            continue;
        }
        if byte == b'"' || byte == b'\'' || byte == b'`' {
            let quote = byte;
            index += 1;
            while index < bytes.len() {
                if bytes[index] == b'\\' {
                    index += 2;
                    continue;
                }
                if bytes[index] == quote {
                    index += 1;
                    break;
                }
                index += 1;
            }
            prev_significant = Some(b'"');
            continue;
        }
        if is_ident_start(byte) {
            let start = index;
            index += 1;
            while index < bytes.len() && is_ident_continue(bytes[index]) {
                index += 1;
            }
            let ident = &source[start..index];
            let after_dot = prev_significant == Some(b'.');
            let is_call = next_non_whitespace(bytes, index) == Some(b'(');
            if !after_dot
                && !is_call
                && !KEYWORDS.contains(&ident)
                && seen.insert(ident.to_string())
            {
                identifiers.push(ident.to_string());
            }
            prev_significant = Some(b'a');
            continue;
        }
        if byte.is_ascii_digit() {
            index += 1;
            while index < bytes.len()
                && (bytes[index].is_ascii_alphanumeric()
                    || matches!(bytes[index], b'.' | b'_' | b'+' | b'-'))
            {
                if matches!(bytes[index], b'+' | b'-')
                    && !matches!(bytes.get(index - 1), Some(b'e' | b'E'))
                {
                    break;
                }
                index += 1;
            }
            prev_significant = Some(b'0');
            continue;
        }
        if !byte.is_ascii_whitespace() {
            prev_significant = Some(byte);
        }
        index += 1;
    }
    identifiers
}
