//! Rewrites bare blackboard identifiers in Rhai scripts according to subtree port remapping.
//!
//! Under the shared-blackboard model a subtree does not get its own blackboard, so references to a
//! remapped port inside scripts must be rewritten to the external blackboard key.

use std::collections::HashMap;

const KEYWORDS: &[&str] = &[
    "let", "const", "if", "else", "switch", "do", "while", "loop", "for", "in", "continue",
    "break", "return", "throw", "try", "catch", "fn", "private", "import", "export", "as",
    "global", "true", "false", "this",
];

/// Rewrites bare identifiers in `source` that match remapping keys whose target is a
/// `{external_key}` pointer (or identity `=`), while leaving string/char literals, comments,
/// member accesses (`obj.field`), function calls (`name(...)`), and keywords untouched.
/// Literal remappings and targets that are not valid Rhai identifiers are left unchanged.
pub fn rewrite_script_keys(source: &str, remap: &HashMap<String, String>) -> String {
    if remap.is_empty() {
        return source.to_string();
    }
    let mut replacements: HashMap<&str, &str> = HashMap::new();
    for (internal, raw) in remap {
        let trimmed = raw.trim();
        let target = if trimmed == "=" || trimmed == "{=}" {
            internal.as_str()
        } else if trimmed.len() >= 3 && trimmed.starts_with('{') && trimmed.ends_with('}') {
            let inner = &trimmed[1..trimmed.len() - 1];
            // `{@key}` addresses the root blackboard; on the shared blackboard that is `key`.
            match inner.strip_prefix('@') {
                Some(rest) if !rest.is_empty() => rest,
                _ => inner,
            }
        } else {
            continue;
        };
        if target == internal {
            continue;
        }
        if is_identifier(internal)
            && is_identifier(target)
            && !is_keyword(internal)
            && !is_keyword(target)
        {
            replacements.insert(internal.as_str(), target);
        }
    }
    if replacements.is_empty() {
        return source.to_string();
    }

    let chars: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    let mut i = 0usize;
    let mut prev_sig: Option<char> = None;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                out.push(chars[i]);
                i += 1;
            }
            prev_sig = Some('/');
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
            prev_sig = Some('/');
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
            prev_sig = Some(quote);
            continue;
        }
        if ch.is_alphabetic() || ch == '_' {
            let start = i;
            i += 1;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let ident: String = chars[start..i].iter().collect();
            let mut next = i;
            while next < chars.len() && chars[next].is_whitespace() {
                next += 1;
            }
            let is_call = next < chars.len() && chars[next] == '(';
            let replacement = if prev_sig != Some('.') && !is_call {
                replacements.get(ident.as_str()).copied()
            } else {
                None
            };
            match replacement {
                Some(target) => out.push_str(target),
                None => out.extend(&chars[start..i]),
            }
            prev_sig = Some(chars[i - 1]);
            continue;
        }
        out.push(ch);
        if !ch.is_whitespace() {
            prev_sig = Some(ch);
        }
        i += 1;
    }
    out
}

fn is_identifier(text: &str) -> bool {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_alphabetic() || first == '_') && chars.all(|ch| ch.is_alphanumeric() || ch == '_')
}

fn is_keyword(text: &str) -> bool {
    KEYWORDS.contains(&text)
}
