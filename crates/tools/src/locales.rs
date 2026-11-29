//! Validation for the application's nested translation catalogs.

use std::collections::{BTreeMap, BTreeSet};

use serde_yaml::{Mapping, Value};

#[cfg(feature = "cli")]
mod workflow;
#[cfg(feature = "cli")]
pub use workflow::run;

/// A validated mapping from contextual translation keys to decoded text.
#[derive(Debug)]
pub struct Catalog {
    messages: BTreeMap<String, String>,
}

impl Catalog {
    /// Read a single YAML catalog, using `path` to label diagnostics.
    ///
    /// # Errors
    /// Rejects invalid YAML, duplicate keys, and invalid key, value or placeholder syntax.
    pub fn parse(path: &str, content: &str) -> Result<Self, String> {
        // Mapping deserialization rejects duplicate YAML keys at every nesting depth.
        let root = serde_yaml::from_str(content).map_err(|error| format!("{path}: {error}"))?;
        let mut messages = BTreeMap::new();
        flatten(root, &mut String::new(), path, &mut messages)?;
        Ok(Self { messages })
    }

    /// Return the decoded messages keyed by their dotted context paths.
    #[must_use]
    pub fn messages(&self) -> &BTreeMap<String, String> {
        &self.messages
    }

    /// Report missing, extra and inconsistent placeholder names against this reference catalog.
    #[must_use]
    pub fn issues(&self, locale: &Self) -> Vec<String> {
        let mut issues = Vec::new();
        for (key, source) in &self.messages {
            let Some(translation) = locale.messages.get(key) else {
                issues.push(format!("Missing key: {key}"));
                continue;
            };
            if source != translation {
                let expected = placeholder_names(source);
                let actual = placeholder_names(translation);
                if expected != actual {
                    issues.push(format!(
                        "Placeholder mismatch: {key} (expected {expected:?}, found {actual:?})"
                    ));
                }
            }
        }
        for key in locale.messages.keys() {
            if !self.messages.contains_key(key) {
                issues.push(format!("Extra key: {key}"));
            }
        }
        issues
    }
}

fn context_segment(segment: &str) -> bool {
    segment
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_lowercase)
        && segment
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

fn placeholders(value: &str) -> impl Iterator<Item = Result<&str, &'static str>> {
    value.match_indices("%{").map(move |(start, _)| {
        let (name, _) = value[start + 2..]
            .split_once('}')
            .ok_or("Unclosed placeholder")?;
        if name.is_empty()
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        {
            return Err("Invalid placeholder");
        }
        Ok(name)
    })
}

fn placeholder_names(value: &str) -> BTreeSet<&str> {
    placeholders(value)
        .collect::<Result<_, _>>()
        .expect("catalog placeholders were validated during parsing")
}

fn flatten(
    mapping: Mapping,
    key: &mut String,
    path: &str,
    messages: &mut BTreeMap<String, String>,
) -> Result<(), String> {
    if mapping.is_empty() {
        return Err(format!("Empty section in {path}: {key}"));
    }
    let parent = key.len();
    for (segment, value) in mapping {
        let segment = segment
            .as_str()
            .filter(|segment| context_segment(segment))
            .ok_or_else(|| format!("Invalid context segment in {path}: {segment:?}"))?;
        if parent != 0 {
            key.push('.');
        }
        key.push_str(segment);
        match value {
            Value::Mapping(children) => flatten(children, key, path, messages)?,
            Value::String(value) if parent != 0 => {
                for placeholder in placeholders(&value) {
                    placeholder.map_err(|error| format!("{path}: {key}: {error} in {value:?}"))?;
                }
                messages.insert(key.clone(), value);
            }
            _ => {
                return Err(format!(
                    "Expected nested string translation in {path}: {key}"
                ));
            }
        }
        key.truncate(parent);
    }
    Ok(())
}
