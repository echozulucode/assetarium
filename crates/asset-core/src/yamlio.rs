//! Structured YAML/TOML writers (compare-then-rename). Owner: WP-12. Contract: implementation-plan §4.9.
//!
//! YAML: parse, refuse if unparseable or newer, change only what the closure changes, keep unknown
//! keys (the type must carry a `#[serde(flatten)]` map, or use [`update_yaml_value`]), render
//! canonically (keys sorted), copy the original to `<file>.bak` first when it differs from its own
//! canonical rendering, write under §4.0 (compare-then-rename). The caller holds the catalog lock.
//!
//! TOML (machine-local files, §4.7) goes through `toml_edit` so comments and layout survive.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

use crate::error::{CoreError, GuardError};
use crate::lock::{atomic_write, compare_then_rename};
use crate::types::BlobHash;

/// Highest `assetarium:` version this build reads and writes, for YAML and machine-local TOML.
pub const FORMAT_VERSION: u32 = 1;
/// Refuse authored files above this size before parsing.
pub const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Changed {
    /// The file was (re)written.
    pub written: bool,
    /// The original was copied to `<file>.bak` first.
    pub backed_up: bool,
}

impl Changed {
    const NO: Changed = Changed {
        written: false,
        backed_up: false,
    };
    pub fn is_changed(self) -> bool {
        self.written
    }
}

fn file_name(path: &Path) -> String {
    path.display().to_string()
}

fn yaml_err(path: &Path, msg: impl ToString) -> CoreError {
    CoreError::Yaml {
        file: file_name(path),
        msg: msg.to_string(),
    }
}

fn toml_err(path: &Path, msg: impl ToString) -> CoreError {
    CoreError::Toml {
        file: file_name(path),
        msg: msg.to_string(),
    }
}

/// `<file>.bak`
pub fn bak_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".bak");
    PathBuf::from(s)
}

fn read_bounded(path: &Path) -> Result<Option<Vec<u8>>, CoreError> {
    match fs::metadata(path) {
        Ok(m) if m.len() > MAX_FILE_BYTES => Err(CoreError::Limit(format!(
            "{} is {} bytes (limit {MAX_FILE_BYTES})",
            path.display(),
            m.len()
        ))),
        Ok(_) => Ok(Some(fs::read(path)?)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Recursively sort object keys.
pub fn canonical(v: Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut kv: Vec<(String, Value)> = m.into_iter().collect();
            kv.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(kv.into_iter().map(|(k, v)| (k, canonical(v))).collect())
        }
        Value::Array(a) => Value::Array(a.into_iter().map(canonical).collect()),
        other => other,
    }
}

/// Canonical YAML text of a value: sorted keys, one trailing LF.
pub fn render_yaml(v: &Value, path: &Path) -> Result<String, CoreError> {
    let mut s = serde_saphyr::to_string(&canonical(v.clone())).map_err(|e| yaml_err(path, e))?;
    if !s.ends_with('\n') {
        s.push('\n');
    }
    Ok(s)
}

fn check_yaml_version(v: &Value, path: &Path) -> Result<(), CoreError> {
    let Value::Object(m) = v else {
        return Err(yaml_err(path, "top level is not a mapping"));
    };
    match m.get("assetarium") {
        None => Ok(()),
        Some(n) => match n.as_u64() {
            Some(found) if found <= u64::from(FORMAT_VERSION) => Ok(()),
            Some(found) => Err(GuardError::NewerFormat {
                file: file_name(path),
                found: u32::try_from(found).unwrap_or(u32::MAX),
                supported: FORMAT_VERSION,
            }
            .into()),
            None => Err(yaml_err(path, "`assetarium` is not a version number")),
        },
    }
}

fn parse_yaml_value(text: &str, path: &Path) -> Result<Value, CoreError> {
    let v: Value = serde_saphyr::from_str(text).map_err(|e| yaml_err(path, e))?;
    check_yaml_version(&v, path)?;
    Ok(v)
}

/// Read and parse a YAML file into `T`, refusing a newer `assetarium:` version.
pub fn load_yaml<T: DeserializeOwned>(path: &Path) -> Result<T, CoreError> {
    let bytes = read_bounded(path)?.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let text = std::str::from_utf8(&bytes).map_err(|e| yaml_err(path, e))?;
    let v = parse_yaml_value(text, path)?;
    serde_json::from_value(v).map_err(|e| yaml_err(path, e))
}

/// The common core. `f` maps the parsed value to `(baseline, edited)`: the baseline is the value
/// after a round trip through the caller's model with no edit, so a closure that changes nothing
/// never rewrites the file.
type Editor<'a> = dyn FnMut(&Value) -> Result<(Value, Value), CoreError> + 'a;

fn update_core(
    path: &Path,
    default: Option<Value>,
    f: &mut Editor<'_>,
) -> Result<Changed, CoreError> {
    let original = read_bounded(path)?;
    let (orig_val, orig_text, expected) = match (&original, default) {
        (Some(bytes), _) => {
            let text = std::str::from_utf8(bytes).map_err(|e| yaml_err(path, e))?;
            (
                parse_yaml_value(text, path)?,
                Some(text),
                Some(BlobHash::of(bytes)),
            )
        }
        (None, Some(d)) => (d, None, None),
        (None, None) => return Err(io::Error::from(io::ErrorKind::NotFound).into()),
    };
    let (baseline, edited) = f(&orig_val)?;
    let (baseline, edited) = (canonical(baseline), canonical(edited));
    if orig_text.is_some() && baseline == edited {
        return Ok(Changed::NO);
    }
    let rendered = render_yaml(&edited, path)?;
    let mut backed_up = false;
    if let Some(text) = orig_text {
        if text != render_yaml(&orig_val, path)? {
            atomic_write(&bak_path(path), text.as_bytes())?;
            backed_up = true;
        }
    }
    compare_then_rename(path, expected, rendered.as_bytes())?;
    Ok(Changed {
        written: true,
        backed_up,
    })
}

/// Edit a YAML file through `T`. `T` must carry unknown keys (`#[serde(flatten)] extra`).
/// The file must exist; see [`update_yaml_or_default`].
pub fn update_yaml<T: Serialize + DeserializeOwned>(
    path: &Path,
    f: impl FnOnce(&mut T),
) -> Result<Changed, CoreError> {
    let mut f = Some(f);
    update_core(path, None, &mut |v| {
        edit_typed(path, v, f.take().expect("called once"))
    })
}

/// Like [`update_yaml`], but a missing file starts from `T::default()`.
pub fn update_yaml_or_default<T: Serialize + DeserializeOwned + Default>(
    path: &Path,
    f: impl FnOnce(&mut T),
) -> Result<Changed, CoreError> {
    let default = serde_json::to_value(T::default()).map_err(|e| yaml_err(path, e))?;
    let mut f = Some(f);
    update_core(path, Some(default), &mut |v| {
        edit_typed(path, v, f.take().expect("called once"))
    })
}

/// Edit the raw mapping directly: unknown keys always survive.
pub fn update_yaml_value(path: &Path, f: impl FnOnce(&mut Value)) -> Result<Changed, CoreError> {
    let mut f = Some(f);
    update_core(path, None, &mut |v| {
        let mut edited = v.clone();
        (f.take().expect("called once"))(&mut edited);
        Ok((v.clone(), edited))
    })
}

fn edit_typed<T: Serialize + DeserializeOwned>(
    path: &Path,
    v: &Value,
    f: impl FnOnce(&mut T),
) -> Result<(Value, Value), CoreError> {
    let mut t: T = serde_json::from_value(v.clone()).map_err(|e| yaml_err(path, e))?;
    let baseline = serde_json::to_value(&t).map_err(|e| yaml_err(path, e))?;
    f(&mut t);
    let edited = serde_json::to_value(&t).map_err(|e| yaml_err(path, e))?;
    Ok((baseline, edited))
}

/// Create a YAML file that must not exist yet.
pub fn create_yaml<T: Serialize>(path: &Path, value: &T) -> Result<(), CoreError> {
    let v = serde_json::to_value(value).map_err(|e| yaml_err(path, e))?;
    let rendered = render_yaml(&v, path)?;
    compare_then_rename(path, None, rendered.as_bytes())
}

// ---------------------------------------------------------------- TOML (machine-local, §4.7)

fn parse_toml_doc(text: &str, path: &Path) -> Result<toml_edit::DocumentMut, CoreError> {
    let doc: toml_edit::DocumentMut = text.parse().map_err(|e| toml_err(path, e))?;
    if let Some(item) = doc.get("assetarium") {
        match item.as_integer() {
            Some(found) if found >= 0 && found <= i64::from(FORMAT_VERSION) => {}
            Some(found) => {
                return Err(GuardError::NewerFormat {
                    file: file_name(path),
                    found: u32::try_from(found).unwrap_or(u32::MAX),
                    supported: FORMAT_VERSION,
                }
                .into())
            }
            None => return Err(toml_err(path, "`assetarium` is not a version number")),
        }
    }
    Ok(doc)
}

/// Read a machine-local TOML file into `T`, refusing a newer `assetarium` version. Unknown keys are ignored.
pub fn load_toml<T: DeserializeOwned>(path: &Path) -> Result<T, CoreError> {
    let bytes = read_bounded(path)?.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let text = std::str::from_utf8(&bytes).map_err(|e| toml_err(path, e))?;
    parse_toml_doc(text, path)?;
    toml::from_str(text).map_err(|e| toml_err(path, e))
}

/// Edit a machine-local TOML file with comments and layout preserved. A missing file starts empty;
/// `assetarium = 1` is inserted when absent. Nothing is written when the text is unchanged.
pub fn update_toml(
    path: &Path,
    f: impl FnOnce(&mut toml_edit::DocumentMut),
) -> Result<Changed, CoreError> {
    let original = read_bounded(path)?;
    let (mut doc, orig_text, expected) = match &original {
        Some(bytes) => {
            let text = std::str::from_utf8(bytes).map_err(|e| toml_err(path, e))?;
            (
                parse_toml_doc(text, path)?,
                text.to_owned(),
                Some(BlobHash::of(bytes)),
            )
        }
        None => (toml_edit::DocumentMut::new(), String::new(), None),
    };
    if doc.get("assetarium").is_none() {
        // Insert at the top so the version leads the file.
        let mut fresh = toml_edit::DocumentMut::new();
        fresh["assetarium"] = toml_edit::value(i64::from(FORMAT_VERSION));
        let rest = doc.to_string();
        let mut merged: toml_edit::DocumentMut = format!("{}{rest}", fresh)
            .parse()
            .map_err(|e| toml_err(path, e))?;
        std::mem::swap(&mut doc, &mut merged);
    }
    f(&mut doc);
    let new_text = doc.to_string();
    if new_text == orig_text {
        return Ok(Changed::NO);
    }
    compare_then_rename(path, expected, new_text.as_bytes())?;
    Ok(Changed {
        written: true,
        backed_up: false,
    })
}

/// Set `table[key] = new`, keeping the existing value's trailing comment and spacing.
/// (Assigning a bare `toml_edit::value(..)` drops the line's comment.)
pub fn toml_set(table: &mut toml_edit::Table, key: &str, mut new: toml_edit::Value) {
    if let Some(old) = table.get(key).and_then(toml_edit::Item::as_value) {
        *new.decor_mut() = old.decor().clone();
    }
    table.insert(key, toml_edit::Item::Value(new));
}
