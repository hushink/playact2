//! BehaviorTree.CPP-compatible JSON export/import for blackboards and trees.
//!
//! Mirrors upstream `ExportBlackboardToJSON` / `ImportBlackboardFromJSON` /
//! `ExportTreeToJSON` / `ImportTreeFromJSON`: built-in scalar and vector values are written as
//! plain JSON (no `{"__type","value"}` envelope), only custom objects would carry `__type`.
//! Custom (non-scalar/non-vector) types are not converted here; use [`super::BlackboardJsonCodec`]
//! for the typed envelope format when custom converters are needed.

use playact2::{Blackboard, LoaderError, Tree, ValueView};
use serde_json::{Map, Value};

use crate::blackboard_json::root_name;

/// Encodes a blackboard as a plain JSON object keyed by entry name (BehaviorTree.CPP wire format).
pub fn export_blackboard_json_compat(blackboard: &Blackboard) -> Result<Value, LoaderError> {
    let mut map = Map::new();
    for key in blackboard.keys() {
        let view = blackboard
            .get_view(&key)
            .ok_or_else(|| LoaderError::new(format!("blackboard key '{key}' disappeared")))?;
        let encoded = encode_view(view)
            .map_err(|message| LoaderError::new(format!("blackboard key '{key}': {message}")))?;
        map.insert(key, encoded);
    }
    Ok(Value::Object(map))
}

/// Imports a plain JSON object (BehaviorTree.CPP `ExportBlackboardToJSON` format) into `blackboard`.
///
/// Validation is atomic. Existing typed entries keep their type and coerce JSON numbers/arrays
/// into it when possible; new entries use upstream's default spelling: `i32` for small integers,
/// `i64`/`u64` for out-of-range integers, `f64` for floats, `bool`, `String`, and homogeneous
/// (a positive value above `i32::MAX` that still fits `i64` decodes as `i64`; larger ones as `u64`)
/// vectors (`Vec<i32>`, `Vec<f64>`, `Vec<bool>`, `Vec<String>`). `null` maps to `()`.
pub fn import_blackboard_json_compat(
    json: &Value,
    blackboard: &mut Blackboard,
) -> Result<(), LoaderError> {
    let decoded = decode_compat_entries(json, blackboard)?;
    for (key, view) in decoded {
        blackboard
            .set_view(&key, view)
            .map_err(|err| LoaderError::new(err.to_string()))?;
    }
    Ok(())
}

fn decode_compat_entries(
    json: &Value,
    blackboard: &Blackboard,
) -> Result<Vec<(String, ValueView)>, LoaderError> {
    let object = json.as_object().ok_or_else(|| {
        LoaderError::new("blackboard JSON must be an object keyed by blackboard key")
    })?;
    let mut decoded: Vec<(String, ValueView)> = Vec::with_capacity(object.len());
    for (key, value) in object {
        let view = match blackboard.get_view(key) {
            Some(existing) => coerce_existing(existing, value).ok_or_else(|| {
                LoaderError::new(format!(
                    "blackboard key '{key}': JSON value cannot be assigned to existing type '{}'",
                    existing.type_name()
                ))
            })?,
            None => decode_fresh(value).map_err(|message| {
                LoaderError::new(format!("blackboard key '{key}': {message}"))
            })?,
        };
        decoded.push((key.clone(), view));
    }
    Ok(decoded)
}

/// Encodes a tree's blackboard as `{ "<tree key>": { entries... } }`, using the tree ID when
/// available and the root node name otherwise (BehaviorTree.CPP `ExportTreeToJSON` format).
pub fn export_tree_json_compat(tree: &Tree) -> Result<Value, LoaderError> {
    let key = tree_key(tree)?;
    let mut object = Map::new();
    object.insert(key, export_blackboard_json_compat(tree.blackboard())?);
    Ok(Value::Object(object))
}

/// Imports a tree JSON object produced by [`export_tree_json_compat`] into the tree's blackboard.
pub fn import_tree_json_compat(json: &Value, tree: &mut Tree) -> Result<(), LoaderError> {
    let object = json
        .as_object()
        .ok_or_else(|| LoaderError::new("tree JSON must be an object keyed by tree key"))?;
    let key = tree_key(tree)?;
    if object.len() != 1 {
        return Err(LoaderError::new(
            "tree JSON must contain exactly one blackboard entry",
        ));
    }
    let blackboard_json = object.get(&key).ok_or_else(|| {
        LoaderError::new(format!(
            "tree JSON is missing the blackboard for tree '{key}'"
        ))
    })?;
    let decoded = decode_compat_entries(blackboard_json, tree.blackboard())?;
    let mut guard = tree.blackboard_mut();
    for (key, view) in decoded {
        guard
            .set_view(&key, view)
            .map_err(|err| LoaderError::new(err.to_string()))?;
    }
    Ok(())
}

fn tree_key(tree: &Tree) -> Result<String, LoaderError> {
    if let Some(id) = tree.tree_id().filter(|id| !id.is_empty()) {
        return Ok(id.to_string());
    }
    root_name(tree)
}

// ---------------------------------------------------------------------------
// Encoding
// ---------------------------------------------------------------------------

trait EncodeJson {
    fn encode_json(&self) -> Result<Value, String>;
}

impl EncodeJson for bool {
    fn encode_json(&self) -> Result<Value, String> {
        Ok(Value::Bool(*self))
    }
}

impl EncodeJson for String {
    fn encode_json(&self) -> Result<Value, String> {
        Ok(Value::String(self.clone()))
    }
}

fn encode_float(value: f64) -> Result<Value, String> {
    serde_json::Number::from_f64(value)
        .map(Value::Number)
        .ok_or_else(|| "non-finite floating point value cannot be encoded as JSON".to_string())
}

impl EncodeJson for f32 {
    fn encode_json(&self) -> Result<Value, String> {
        encode_float(f64::from(*self))
    }
}

impl EncodeJson for f64 {
    fn encode_json(&self) -> Result<Value, String> {
        encode_float(*self)
    }
}

macro_rules! impl_encode_int {
    ($($ty:ty),* $(,)?) => {
        $(
            impl EncodeJson for $ty {
                fn encode_json(&self) -> Result<Value, String> {
                    let value = *self as i128;
                    if (i64::MIN as i128..=i64::MAX as i128).contains(&value) {
                        Ok(Value::from(value as i64))
                    } else if (0..=u64::MAX as i128).contains(&value) {
                        Ok(Value::from(value as u64))
                    } else {
                        Err(format!(
                            "integer value {self} does not fit in a JSON number"
                        ))
                    }
                }
            }
        )*
    };
}

impl_encode_int!(i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, usize);

impl EncodeJson for u128 {
    fn encode_json(&self) -> Result<Value, String> {
        if *self <= u64::MAX as u128 {
            Ok(Value::from(*self as u64))
        } else {
            Err(format!(
                "integer value {self} does not fit in a JSON number"
            ))
        }
    }
}

fn encode_view(view: &ValueView) -> Result<Value, String> {
    macro_rules! encode_kinds {
        ($($ty:ty),* $(,)?) => {
            $(
                if let Some(value) = view.downcast_ref::<$ty>() {
                    return value.encode_json();
                }
                if let Some(values) = view.downcast_ref::<Vec<$ty>>() {
                    let mut out = Vec::with_capacity(values.len());
                    for value in values {
                        out.push(value.encode_json()?);
                    }
                    return Ok(Value::Array(out));
                }
            )*
        };
    }
    encode_kinds!(
        bool, String, i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize, f32, f64
    );
    if view.is::<()>() {
        return Ok(Value::Null);
    }
    Err(format!(
        "unsupported blackboard value type '{}' for BehaviorTree.CPP JSON export",
        view.type_name()
    ))
}

// ---------------------------------------------------------------------------
// Decoding
// ---------------------------------------------------------------------------

trait FromJson: Sized {
    fn from_json(value: &Value) -> Option<Self>;
}

impl FromJson for bool {
    fn from_json(value: &Value) -> Option<Self> {
        value.as_bool()
    }
}

impl FromJson for String {
    fn from_json(value: &Value) -> Option<Self> {
        value.as_str().map(str::to_string)
    }
}

macro_rules! impl_from_json_int {
    ($($ty:ty),* $(,)?) => {
        $(
            impl FromJson for $ty {
                fn from_json(value: &Value) -> Option<Self> {
                    if let Some(number) = value.as_i64() {
                        return <$ty>::try_from(number).ok();
                    }
                    if let Some(number) = value.as_u64() {
                        return <$ty>::try_from(number).ok();
                    }
                    let number = value.as_f64()?;
                    if !number.is_finite() || number.fract() != 0.0 {
                        return None;
                    }
                    if number < <$ty>::MIN as f64 || number > <$ty>::MAX as f64 {
                        return None;
                    }
                    Some(number as $ty)
                }
            }
        )*
    };
}

impl_from_json_int!(
    i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize
);

macro_rules! impl_from_json_float {
    ($($ty:ty),* $(,)?) => {
        $(
            impl FromJson for $ty {
                fn from_json(value: &Value) -> Option<Self> {
                    let number = value.as_f64()?;
                    if !number.is_finite() {
                        return None;
                    }
                    let converted = number as $ty;
                    converted.is_finite().then_some(converted)
                }
            }
        )*
    };
}

impl_from_json_float!(f32, f64);

fn decode_fresh(value: &Value) -> Result<ValueView, String> {
    match value {
        Value::Null => Ok(ValueView::new(())),
        Value::Bool(flag) => Ok(ValueView::new(*flag)),
        Value::String(text) => Ok(ValueView::new(text.clone())),
        Value::Number(number) => {
            if let Some(integer) = number.as_i64() {
                if (i32::MIN as i64..=i32::MAX as i64).contains(&integer) {
                    return Ok(ValueView::new(integer as i32));
                }
                return Ok(ValueView::new(integer));
            }
            if let Some(integer) = number.as_u64() {
                return Ok(ValueView::new(integer));
            }
            number
                .as_f64()
                .map(ValueView::new)
                .ok_or_else(|| "number cannot be represented".to_string())
        }
        Value::Array(items) => decode_array(items),
        Value::Object(object) => {
            if let Some(type_name) = object.get("__type").and_then(Value::as_str) {
                Err(format!(
                    "JSON type '{type_name}' is not registered with the compat codec"
                ))
            } else {
                Err("JSON object is missing the string field '__type'".to_string())
            }
        }
    }
}

fn decode_array(items: &[Value]) -> Result<ValueView, String> {
    let Some(first) = items.first() else {
        return Err("empty JSON array is missing the field '__type'".to_string());
    };
    if first.is_string() {
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            out.push(
                item.as_str()
                    .ok_or_else(|| "array mixes strings with other JSON types".to_string())?
                    .to_string(),
            );
        }
        return Ok(ValueView::new(out));
    }
    if first.is_boolean() {
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            out.push(
                item.as_bool()
                    .ok_or_else(|| "array mixes booleans with other JSON types".to_string())?,
            );
        }
        return Ok(ValueView::new(out));
    }
    if first.is_number() {
        // The type comes from the first element: integers decode as `Vec<i32>`, floats as `Vec<f64>`.
        if first.is_i64() || first.is_u64() {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(
                    i32::from_json(item)
                        .ok_or_else(|| "array element is not a valid 32-bit integer".to_string())?,
                );
            }
            return Ok(ValueView::new(out));
        }
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            out.push(
                item.as_f64()
                    .filter(|number| number.is_finite())
                    .ok_or_else(|| "array mixes numbers with other JSON types".to_string())?,
            );
        }
        return Ok(ValueView::new(out));
    }
    if let Some(object) = first.as_object() {
        return match object.get("__type").and_then(Value::as_str) {
            Some(type_name) => Err(format!(
                "JSON type '{type_name}' is not registered with the compat codec"
            )),
            None => Err("JSON object is missing the string field '__type'".to_string()),
        };
    }
    Err("unsupported JSON array element shape".to_string())
}

fn coerce_existing(existing: &ValueView, value: &Value) -> Option<ValueView> {
    if existing.is::<()>() {
        return value.is_null().then(|| ValueView::new(()));
    }
    macro_rules! coerce_scalars {
        ($($ty:ty),* $(,)?) => {
            $(
                if existing.is::<$ty>() {
                    return <$ty>::from_json(value).map(ValueView::new);
                }
            )*
        };
    }
    coerce_scalars!(
        bool, String, i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize, f32, f64
    );
    macro_rules! coerce_vectors {
        ($($ty:ty),* $(,)?) => {
            $(
                if existing.is::<Vec<$ty>>() {
                    let items = value.as_array()?;
                    let mut out = Vec::with_capacity(items.len());
                    for item in items {
                        out.push(<$ty>::from_json(item)?);
                    }
                    return Some(ValueView::new(out));
                }
            )*
        };
    }
    coerce_vectors!(
        bool, String, i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize, f32, f64
    );
    None
}
