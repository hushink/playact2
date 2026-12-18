//! Script evaluator.

use std::cmp::Ordering;

use crate::env::ScriptEnv;
use crate::error::ScriptError;
use crate::parser::{AssignOp, BinaryOp, Expr, Script, UnaryOp};
use crate::value::ScriptValue;

const MAX_STRING_LEN: usize = 1024 * 1024;

fn bounded_concat(left: &str, right: &str) -> Result<String, ScriptError> {
    let total = left
        .len()
        .checked_add(right.len())
        .filter(|len| *len <= MAX_STRING_LEN)
        .ok_or_else(|| {
            ScriptError::eval(format!(
                "string length limit of {MAX_STRING_LEN} bytes exceeded"
            ))
        })?;
    let mut joined = String::with_capacity(total);
    joined.push_str(left);
    joined.push_str(right);
    Ok(joined)
}

/// Parses and evaluates a script.
pub fn eval_script(source: &str, env: &mut dyn ScriptEnv) -> Result<ScriptValue, ScriptError> {
    Script::parse(source)?.eval(env)
}

impl Script {
    /// Executes the script in the current variable environment and returns the last statement's value.
    pub fn eval(&self, env: &mut dyn ScriptEnv) -> Result<ScriptValue, ScriptError> {
        let mut last = ScriptValue::Int(0);
        for statement in &self.statements {
            last = eval_expr(statement, env)?;
        }
        Ok(last)
    }
}

fn eval_expr(expr: &Expr, env: &mut dyn ScriptEnv) -> Result<ScriptValue, ScriptError> {
    match expr {
        Expr::Int(value) => Ok(ScriptValue::Int(*value)),
        Expr::Double(value) => Ok(ScriptValue::Double(*value)),
        Expr::Str(value) => Ok(ScriptValue::String(value.clone())),
        Expr::Var(name) => match env.get(name)? {
            Some(value) => Ok(value),
            None => env
                .get_enum(name)
                .map(ScriptValue::Int)
                .ok_or_else(|| ScriptError::eval(format!("unknown variable '{name}'"))),
        },
        Expr::Unary(op, inner) => {
            let value = eval_expr(inner, env)?;
            eval_unary(*op, value)
        }
        Expr::Binary(BinaryOp::And, left, right) => {
            let left = eval_expr(left, env)?;
            if !left.truthy() {
                return Ok(ScriptValue::Int(0));
            }
            let right = eval_expr(right, env)?;
            Ok(ScriptValue::Int(i64::from(right.truthy())))
        }
        Expr::Binary(BinaryOp::Or, left, right) => {
            let left = eval_expr(left, env)?;
            if left.truthy() {
                return Ok(ScriptValue::Int(1));
            }
            let right = eval_expr(right, env)?;
            Ok(ScriptValue::Int(i64::from(right.truthy())))
        }
        Expr::Binary(op, left, right) => {
            let left = eval_expr(left, env)?;
            let right = eval_expr(right, env)?;
            eval_binary(*op, &left, &right)
        }
        Expr::CompareChain(operands, ops) => {
            let mut left = eval_expr(&operands[0], env)?;
            for (op, operand) in ops.iter().zip(&operands[1..]) {
                let right = eval_expr(operand, env)?;
                if !eval_comparison(*op, &left, &right)?.truthy() {
                    return Ok(ScriptValue::Int(0));
                }
                left = right;
            }
            Ok(ScriptValue::Int(1))
        }
        Expr::Ternary(condition, then_branch, else_branch) => {
            let condition = eval_expr(condition, env)?;
            if condition.truthy() {
                eval_expr(then_branch, env)
            } else {
                eval_expr(else_branch, env)
            }
        }
        Expr::Assign(op, name, rhs) => {
            let value = eval_expr(rhs, env)?;
            match op {
                AssignOp::Create => {
                    env.set(name, &value)?;
                    Ok(value)
                }
                AssignOp::Set => {
                    require_existing(env, name)?;
                    env.set(name, &value)?;
                    Ok(value)
                }
                AssignOp::Add
                | AssignOp::Sub
                | AssignOp::Mul
                | AssignOp::Div
                | AssignOp::Rem
                | AssignOp::BitAnd
                | AssignOp::BitOr
                | AssignOp::BitXor => {
                    let current = require_existing(env, name)?;
                    let new_value =
                        match op {
                            AssignOp::Add => add_values(&current, &value)?,
                            AssignOp::Sub => sub_values(&current, &value)?,
                            AssignOp::Mul => mul_values(&current, &value)?,
                            AssignOp::Div => match (&current, &value) {
                                (ScriptValue::Int(left), ScriptValue::Int(right)) => {
                                    if *right == 0 {
                                        return Err(ScriptError::eval("division by zero"));
                                    }
                                    left.checked_div(*right).map(ScriptValue::Int).ok_or_else(
                                        || ScriptError::eval("integer overflow in division"),
                                    )?
                                }
                                _ => div_values(&current, &value)?,
                            },
                            AssignOp::Rem => rem_values(&current, &value)?,
                            AssignOp::BitAnd => eval_binary(BinaryOp::BitAnd, &current, &value)?,
                            AssignOp::BitOr => eval_binary(BinaryOp::BitOr, &current, &value)?,
                            AssignOp::BitXor => eval_binary(BinaryOp::BitXor, &current, &value)?,
                            _ => unreachable!(),
                        };
                    env.set(name, &new_value)?;
                    Ok(new_value)
                }
            }
        }
        Expr::Call(name, args) => {
            let mut values = Vec::with_capacity(args.len());
            for arg in args {
                values.push(eval_expr(arg, env)?);
            }
            eval_call(env, name, &values)
        }
    }
}

fn ensure_arity(name: &str, args: &[ScriptValue], expected: usize) -> Result<(), ScriptError> {
    if args.len() != expected {
        return Err(ScriptError::eval(format!(
            "function '{name}' expects {expected} argument{}, got {}",
            if expected == 1 { "" } else { "s" },
            args.len()
        )));
    }
    Ok(())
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

fn eval_call(
    env: &mut dyn ScriptEnv,
    name: &str,
    args: &[ScriptValue],
) -> Result<ScriptValue, ScriptError> {
    if matches!(name, "abs" | "min" | "max" | "int" | "double" | "string") {
        return eval_builtin(name, args);
    }
    match env.call_function(name, args) {
        Some(result) => result,
        None => Err(ScriptError::eval(format!("unknown function '{name}'"))),
    }
}

fn eval_builtin(name: &str, args: &[ScriptValue]) -> Result<ScriptValue, ScriptError> {
    match name {
        "abs" => {
            ensure_arity(name, args, 1)?;
            match to_num(&args[0])? {
                Num::Int(value) => value
                    .checked_abs()
                    .map(ScriptValue::Int)
                    .ok_or_else(|| ScriptError::eval("integer overflow in abs")),
                Num::Double(value) => Ok(ScriptValue::Double(value.abs())),
            }
        }
        "min" | "max" => {
            ensure_arity(name, args, 2)?;
            let left = to_num(&args[0])?;
            let right = to_num(&args[1])?;
            let is_min = name == "min";
            match (left, right) {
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
        "int" => {
            ensure_arity(name, args, 1)?;
            convert_to_int(&args[0]).map(ScriptValue::Int)
        }
        "double" => {
            ensure_arity(name, args, 1)?;
            convert_to_double(&args[0]).map(ScriptValue::Double)
        }
        "string" => {
            ensure_arity(name, args, 1)?;
            Ok(ScriptValue::String(format_value(&args[0])))
        }
        other => Err(ScriptError::eval(format!("unknown function '{other}'"))),
    }
}

fn require_existing(env: &dyn ScriptEnv, name: &str) -> Result<ScriptValue, ScriptError> {
    env.get(name)?.ok_or_else(|| {
        ScriptError::eval(format!(
            "variable '{name}' is not defined; use ':=' to create it"
        ))
    })
}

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

fn add_values(left: &ScriptValue, right: &ScriptValue) -> Result<ScriptValue, ScriptError> {
    if let (ScriptValue::String(a), ScriptValue::String(b)) = (left, right) {
        return Ok(ScriptValue::String(bounded_concat(a, b)?));
    }
    let a = to_num(left)?;
    let b = to_num(right)?;
    match (a, b) {
        (Num::Int(x), Num::Int(y)) => x
            .checked_add(y)
            .map(ScriptValue::Int)
            .ok_or_else(|| ScriptError::eval("integer overflow in addition")),
        _ => Ok(ScriptValue::Double(a.as_f64() + b.as_f64())),
    }
}

fn sub_values(left: &ScriptValue, right: &ScriptValue) -> Result<ScriptValue, ScriptError> {
    let a = to_num(left)?;
    let b = to_num(right)?;
    match (a, b) {
        (Num::Int(x), Num::Int(y)) => x
            .checked_sub(y)
            .map(ScriptValue::Int)
            .ok_or_else(|| ScriptError::eval("integer overflow in subtraction")),
        _ => Ok(ScriptValue::Double(a.as_f64() - b.as_f64())),
    }
}

fn mul_values(left: &ScriptValue, right: &ScriptValue) -> Result<ScriptValue, ScriptError> {
    let a = to_num(left)?;
    let b = to_num(right)?;
    match (a, b) {
        (Num::Int(x), Num::Int(y)) => x
            .checked_mul(y)
            .map(ScriptValue::Int)
            .ok_or_else(|| ScriptError::eval("integer overflow in multiplication")),
        _ => Ok(ScriptValue::Double(a.as_f64() * b.as_f64())),
    }
}

fn div_values(left: &ScriptValue, right: &ScriptValue) -> Result<ScriptValue, ScriptError> {
    let a = to_num(left)?;
    let b = to_num(right)?;
    Ok(ScriptValue::Double(a.as_f64() / b.as_f64()))
}

fn rem_values(left: &ScriptValue, right: &ScriptValue) -> Result<ScriptValue, ScriptError> {
    let a = to_num(left)?;
    let b = to_num(right)?;
    match (a, b) {
        (Num::Int(x), Num::Int(y)) => {
            if y == 0 {
                return Err(ScriptError::eval("division by zero in remainder"));
            }
            x.checked_rem(y)
                .map(ScriptValue::Int)
                .ok_or_else(|| ScriptError::eval("integer overflow in remainder"))
        }
        _ => {
            if b.as_f64() == 0.0 {
                return Err(ScriptError::eval("division by zero in remainder"));
            }
            Ok(ScriptValue::Double(a.as_f64() % b.as_f64()))
        }
    }
}

fn numeric_pair(left: &ScriptValue, right: &ScriptValue) -> Option<(Num, Num)> {
    match (to_num(left), to_num(right)) {
        (Ok(a), Ok(b)) => Some((a, b)),
        _ => None,
    }
}

fn values_equal(left: &ScriptValue, right: &ScriptValue) -> bool {
    if let Some((a, b)) = numeric_pair(left, right) {
        return match (a, b) {
            (Num::Int(x), Num::Int(y)) => x == y,
            _ => {
                let (x, y) = (a.as_f64(), b.as_f64());
                x == y || (x - y).abs() <= f64::from(f32::EPSILON)
            }
        };
    }
    match (left, right) {
        (ScriptValue::String(a), ScriptValue::String(b)) => a == b,
        _ => false,
    }
}

fn compare_values(left: &ScriptValue, right: &ScriptValue) -> Result<Ordering, ScriptError> {
    if let Some((a, b)) = numeric_pair(left, right) {
        return match (a, b) {
            (Num::Int(x), Num::Int(y)) => Ok(x.cmp(&y)),
            _ => a
                .as_f64()
                .partial_cmp(&b.as_f64())
                .ok_or_else(|| ScriptError::eval("cannot compare NaN values")),
        };
    }
    if let (ScriptValue::String(a), ScriptValue::String(b)) = (left, right) {
        return Ok(a.cmp(b));
    }
    Err(ScriptError::eval(format!(
        "cannot compare {} with {}",
        left.type_name(),
        right.type_name()
    )))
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

fn eval_unary(op: UnaryOp, value: ScriptValue) -> Result<ScriptValue, ScriptError> {
    match op {
        UnaryOp::Not => Ok(ScriptValue::Int(i64::from(!value.truthy()))),
        UnaryOp::Neg => match to_num(&value)? {
            Num::Int(value) => value
                .checked_neg()
                .map(ScriptValue::Int)
                .ok_or_else(|| ScriptError::eval("integer overflow in negation")),
            Num::Double(value) => Ok(ScriptValue::Double(-value)),
        },
        UnaryOp::Plus => match to_num(&value)? {
            Num::Int(value) => Ok(ScriptValue::Int(value)),
            Num::Double(value) => Ok(ScriptValue::Double(value)),
        },
        UnaryOp::BitNot => match value {
            ScriptValue::Int(value) => Ok(ScriptValue::Int(!value)),
            other => Err(ScriptError::eval(format!(
                "bitwise complement requires an integer operand, got {}",
                other.type_name()
            ))),
        },
    }
}

fn eval_comparison(
    op: BinaryOp,
    left: &ScriptValue,
    right: &ScriptValue,
) -> Result<ScriptValue, ScriptError> {
    match op {
        BinaryOp::Eq => Ok(ScriptValue::Int(i64::from(values_equal(left, right)))),
        BinaryOp::Ne => Ok(ScriptValue::Int(i64::from(!values_equal(left, right)))),
        BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
            let ordering = compare_values(left, right)?;
            let result = match op {
                BinaryOp::Lt => ordering == Ordering::Less,
                BinaryOp::Le => ordering != Ordering::Greater,
                BinaryOp::Gt => ordering == Ordering::Greater,
                BinaryOp::Ge => ordering != Ordering::Less,
                _ => unreachable!(),
            };
            Ok(ScriptValue::Int(i64::from(result)))
        }
        _ => unreachable!("not a comparison operator"),
    }
}

fn eval_binary(
    op: BinaryOp,
    left: &ScriptValue,
    right: &ScriptValue,
) -> Result<ScriptValue, ScriptError> {
    match op {
        BinaryOp::Add => add_values(left, right),
        BinaryOp::Sub => sub_values(left, right),
        BinaryOp::Mul => mul_values(left, right),
        BinaryOp::Div => div_values(left, right),
        BinaryOp::Rem => rem_values(left, right),
        BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor => {
            let (ScriptValue::Int(a), ScriptValue::Int(b)) = (left, right) else {
                return Err(ScriptError::eval(
                    "bitwise operators require integer operands",
                ));
            };
            let result = match op {
                BinaryOp::BitAnd => a & b,
                BinaryOp::BitOr => a | b,
                BinaryOp::BitXor => a ^ b,
                _ => unreachable!(),
            };
            Ok(ScriptValue::Int(result))
        }
        BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
            eval_comparison(op, left, right)
        }
        BinaryOp::And | BinaryOp::Or => unreachable!("logical operators are short-circuited"),
        BinaryOp::Concat => {
            let left = format_value(left);
            let right = format_value(right);
            Ok(ScriptValue::String(bounded_concat(&left, &right)?))
        }
    }
}
