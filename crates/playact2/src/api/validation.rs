//! Upstream-compatible name validation rules for model/node type names, port names, and instance names.

const RESERVED_PORT_NAMES: &[&str] = &[
    "ID",
    "name",
    "_description",
    "_skipIf",
    "_successIf",
    "_failureIf",
    "_while",
    "_onlyIf",
    "_onStart",
    "_onSuccess",
    "_onFailure",
    "_onHalted",
    "_post",
    "_autoremap",
    "__shared_blackboard",
];

/// Validates a model / node type / tree ID name (non-empty, not `Root`/`root`, no forbidden chars).
pub fn validate_model_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("model name must not be empty".to_string());
    }
    if name == "Root" || name == "root" {
        return Err(format!(
            "'{name}' is reserved and cannot be used as a node type name"
        ));
    }
    if let Some(ch) = find_forbidden_char(name) {
        return Err(format!(
            "model name '{name}' contains forbidden character {}",
            describe_char(ch)
        ));
    }
    Ok(())
}

/// Validates a port name declared in a node model (non-empty, not starting with a digit, no forbidden
/// characters, not a reserved attribute).
pub fn validate_port_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("port name must not be empty".to_string());
    }
    if name.starts_with(|ch: char| ch.is_ascii_digit()) {
        return Err(format!("port name '{name}' cannot start with a digit"));
    }
    if let Some(ch) = find_forbidden_char(name) {
        return Err(format!(
            "port name '{name}' contains forbidden character {}",
            describe_char(ch)
        ));
    }
    if is_reserved_port_name(name) {
        return Err(format!("port name '{name}' is a reserved attribute name"));
    }
    Ok(())
}

/// Validates a port name used on a node instance / registered manifest (stricter: must begin with a
/// letter, in addition to the model port rules).
pub fn validate_allowed_port_name(name: &str) -> Result<(), String> {
    validate_port_name(name)?;
    if !name.chars().next().is_some_and(char::is_alphabetic) {
        return Err(format!("port name '{name}' must begin with a letter"));
    }
    Ok(())
}

/// Validates an instance name (may be empty; spaces, dots and Unicode are allowed; XML-illegal
/// control characters are rejected).
pub fn validate_instance_name(name: &str) -> Result<(), String> {
    for ch in name.chars() {
        let code = ch as u32;
        if code == 127 || (code < 32 && code != 0x09 && code != 0x0A && code != 0x0D) {
            return Err(format!(
                "instance name '{name}' contains invalid control character (ASCII {code})"
            ));
        }
    }
    Ok(())
}

/// Whether the name is a reserved port attribute (`ID`, `name`, `_failureIf`, ..., `_autoremap`,
/// `__shared_blackboard`).
pub fn is_reserved_port_name(name: &str) -> bool {
    RESERVED_PORT_NAMES.contains(&name)
}

fn find_forbidden_char(name: &str) -> Option<char> {
    name.chars().find(|&ch| {
        let code = ch as u32;
        if code >= 0x80 {
            return false;
        }
        code < 32
            || code == 127
            || matches!(
                ch,
                ' ' | '<' | '>' | '&' | '"' | '\'' | '/' | '\\' | ':' | '*' | '?' | '|' | '.'
            )
    })
}

fn describe_char(ch: char) -> String {
    let code = ch as u32;
    if code < 32 || code == 127 {
        format!("control character (ASCII {code})")
    } else {
        format!("'{ch}'")
    }
}
