//! JSON export/import for blackboard and tree state with typed value envelopes.
//!
//! Every blackboard entry is encoded as `{"__type": "<registered type name>", "value": <json>}` so
//! strongly-typed values (including integer widths and custom types) round-trip exactly.

use std::collections::HashMap;
use std::fmt;

use playact2::{Blackboard, LoaderError, Tree, ValueView};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

type EncodeFn = fn(&ValueView) -> Option<Value>;
type DecodeFn = fn(&Value) -> Result<ValueView, String>;

struct EncodeEntry {
    type_name: String,
    encode: EncodeFn,
}

/// Registry of typed JSON converters for blackboard export/import.
///
/// [`BlackboardJsonCodec::new`] pre-registers `bool`, all integer widths, `f32`/`f64`, `String`,
/// and `Vec<T>` for each of them. Register custom types (and vectors of them) with
/// [`BlackboardJsonCodec::with_type`] / [`BlackboardJsonCodec::register`].
pub struct BlackboardJsonCodec {
    encode: HashMap<&'static str, EncodeEntry>,
    decode: HashMap<String, DecodeFn>,
}

impl fmt::Debug for BlackboardJsonCodec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BlackboardJsonCodec")
            .field("encode_types", &self.encode.len())
            .field("decode_types", &self.decode.len())
            .finish()
    }
}

impl Default for BlackboardJsonCodec {
    fn default() -> Self {
        Self::new()
    }
}

impl BlackboardJsonCodec {
    /// Creates a codec with built-in scalar and `Vec<T>` converters registered.
    pub fn new() -> Self {
        let mut codec = Self {
            encode: HashMap::new(),
            decode: HashMap::new(),
        };
        macro_rules! register_builtins {
            ($($ty:ty => $name:literal),* $(,)?) => {
                $( codec.register::<$ty>($name); )*
            };
        }
        register_builtins!(
            bool => "bool",
            i8 => "i8",
            i16 => "i16",
            i32 => "i32",
            i64 => "i64",
            i128 => "i128",
            isize => "isize",
            u8 => "u8",
            u16 => "u16",
            u32 => "u32",
            u64 => "u64",
            u128 => "u128",
            usize => "usize",
            f32 => "f32",
            f64 => "f64",
            String => "String",
        );
        codec
    }

    /// Builder form of [`BlackboardJsonCodec::register`].
    pub fn with_type<T>(mut self, type_name: impl Into<String>) -> Self
    where
        T: Send + Sync + 'static + Serialize + DeserializeOwned,
    {
        self.register::<T>(type_name);
        self
    }

    /// Registers `T` under `type_name` (also registers `Vec<T>` as `Vec<type_name>`).
    pub fn register<T>(&mut self, type_name: impl Into<String>)
    where
        T: Send + Sync + 'static + Serialize + DeserializeOwned,
    {
        let type_name = type_name.into();
        self.encode.insert(
            std::any::type_name::<T>(),
            EncodeEntry {
                type_name: type_name.clone(),
                encode: encode_value::<T>,
            },
        );
        self.decode.insert(type_name.clone(), decode_value::<T>);

        let vec_name = format!("Vec<{type_name}>");
        self.encode.insert(
            std::any::type_name::<Vec<T>>(),
            EncodeEntry {
                type_name: vec_name.clone(),
                encode: encode_value::<Vec<T>>,
            },
        );
        self.decode.insert(vec_name, decode_value::<Vec<T>>);
    }

    /// Encodes all blackboard entries as a JSON object keyed by entry name.
    pub fn to_json(&self, blackboard: &Blackboard) -> Result<Value, LoaderError> {
        let mut map = Map::new();
        for key in blackboard.keys() {
            let view = blackboard
                .get_view(&key)
                .ok_or_else(|| LoaderError::new(format!("blackboard key '{key}' disappeared")))?;
            let entry = self.encode.get(view.type_name()).ok_or_else(|| {
                LoaderError::new(format!(
                    "unsupported blackboard value type '{}' for key '{key}'",
                    view.type_name()
                ))
            })?;
            let encoded = (entry.encode)(view).ok_or_else(|| {
                LoaderError::new(format!("failed to encode blackboard key '{key}' as JSON"))
            })?;
            let mut envelope = Map::new();
            envelope.insert("__type".to_string(), Value::String(entry.type_name.clone()));
            envelope.insert("value".to_string(), encoded);
            map.insert(key, Value::Object(envelope));
        }
        Ok(Value::Object(map))
    }

    fn decode_entries(
        &self,
        json: &Value,
        blackboard: &Blackboard,
    ) -> Result<Vec<(String, ValueView)>, LoaderError> {
        let object = json.as_object().ok_or_else(|| {
            LoaderError::new("blackboard JSON must be an object keyed by blackboard key")
        })?;
        let mut decoded: Vec<(String, ValueView)> = Vec::with_capacity(object.len());
        for (key, value) in object {
            let envelope = value.as_object().ok_or_else(|| {
                LoaderError::new(format!(
                    "blackboard key '{key}': expected an object with '__type' and 'value'"
                ))
            })?;
            let type_name = envelope
                .get("__type")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    LoaderError::new(format!("blackboard key '{key}': missing string '__type'"))
                })?;
            let payload = envelope.get("value").ok_or_else(|| {
                LoaderError::new(format!("blackboard key '{key}': missing 'value'"))
            })?;
            let decode = self.decode.get(type_name).ok_or_else(|| {
                LoaderError::new(format!(
                    "blackboard key '{key}': unknown value type '{type_name}'"
                ))
            })?;
            let view = decode(payload).map_err(|message| {
                LoaderError::new(format!("blackboard key '{key}': {message}"))
            })?;
            if let Some(existing) = blackboard.get_view(key)
                && !existing.is_same_type(&view)
            {
                return Err(LoaderError::new(format!(
                    "blackboard key '{key}': existing type '{}' does not match JSON type '{}'",
                    existing.type_name(),
                    view.type_name()
                )));
            }
            decoded.push((key.clone(), view));
        }
        Ok(decoded)
    }

    /// Decodes a JSON object produced by [`BlackboardJsonCodec::to_json`] into `blackboard`.
    ///
    /// Validation is atomic: every entry is decoded and checked against existing types before any
    /// write. Successful writes update sequence numbers/timestamps and notify subscribers.
    pub fn from_json(&self, json: &Value, blackboard: &mut Blackboard) -> Result<(), LoaderError> {
        let decoded = self.decode_entries(json, blackboard)?;
        for (key, view) in decoded {
            blackboard
                .set_view(&key, view)
                .map_err(|err| LoaderError::new(err.to_string()))?;
        }
        Ok(())
    }

    /// Encodes a tree's blackboard as `{ "<root node name>": { blackboard } }`.
    pub fn tree_to_json(&self, tree: &Tree) -> Result<Value, LoaderError> {
        let root_name = root_name(tree)?;
        let mut object = Map::new();
        object.insert(root_name, self.to_json(tree.blackboard())?);
        Ok(Value::Object(object))
    }

    /// Decodes a tree JSON object produced by [`BlackboardJsonCodec::tree_to_json`] into the tree's
    /// blackboard. The JSON must contain exactly one entry keyed by the tree's root node name.
    pub fn tree_from_json(&self, json: &Value, tree: &mut Tree) -> Result<(), LoaderError> {
        let object = json.as_object().ok_or_else(|| {
            LoaderError::new("tree JSON must be an object keyed by the tree root name")
        })?;
        let root_name = root_name(tree)?;
        if object.len() != 1 {
            return Err(LoaderError::new(
                "tree JSON must contain exactly one blackboard entry",
            ));
        }
        let blackboard_json = object.get(&root_name).ok_or_else(|| {
            LoaderError::new(format!(
                "tree JSON is missing the blackboard for tree '{root_name}'"
            ))
        })?;
        let decoded = self.decode_entries(blackboard_json, tree.blackboard())?;
        let mut guard = tree.blackboard_mut();
        for (key, view) in decoded {
            guard
                .set_view(&key, view)
                .map_err(|err| LoaderError::new(err.to_string()))?;
        }
        Ok(())
    }
}

pub(crate) fn root_name(tree: &Tree) -> Result<String, LoaderError> {
    let root_id = tree.root_id();
    tree.tree_snapshot()
        .nodes
        .into_iter()
        .find(|node| node.id == root_id)
        .map(|node| node.name)
        .ok_or_else(|| LoaderError::new("tree has no root node"))
}

fn encode_value<T: Serialize + 'static>(view: &ValueView) -> Option<Value> {
    let value = view.downcast_ref::<T>()?;
    serde_json::to_value(value).ok()
}

fn decode_value<T: DeserializeOwned + Send + Sync + 'static>(
    value: &Value,
) -> Result<ValueView, String> {
    serde_json::from_value::<T>(value.clone())
        .map(ValueView::new)
        .map_err(|err| err.to_string())
}

/// Encodes a blackboard using the default built-in codec.
pub fn export_blackboard_json(blackboard: &Blackboard) -> Result<Value, LoaderError> {
    BlackboardJsonCodec::new().to_json(blackboard)
}

/// Decodes a blackboard using the default built-in codec.
pub fn import_blackboard_json(
    json: &Value,
    blackboard: &mut Blackboard,
) -> Result<(), LoaderError> {
    BlackboardJsonCodec::new().from_json(json, blackboard)
}

/// Encodes a tree's blackboard using the default built-in codec.
pub fn export_tree_json(tree: &Tree) -> Result<Value, LoaderError> {
    BlackboardJsonCodec::new().tree_to_json(tree)
}

/// Decodes a tree's blackboard using the default built-in codec.
pub fn import_tree_json(json: &Value, tree: &mut Tree) -> Result<(), LoaderError> {
    BlackboardJsonCodec::new().tree_from_json(json, tree)
}
