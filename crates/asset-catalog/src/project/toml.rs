//! Project import: `assets.toml` (authored, committed). Owner: WP-22. Contract: implementation-plan §11.
//!
//! Read with `toml_edit` (comments and unknown keys survive edits); edited only through
//! [`upsert`], which goes through the structured writer of `asset-core` (compare-then-rename).
//! Nothing in this file is an absolute path (I2): `vendor_dir` and every `dest` are validated
//! `RelPath`s, relative to the project root.

use std::path::Path;
use std::str::FromStr;

use asset_core::error::{CoreError, GuardError};
use asset_core::types::{AssetId, FormatId, Handle};
use asset_core::yamlio;
use asset_core::RelPath;

use crate::CatalogError;

pub const FILE: &str = "assets.toml";
pub const FORMAT_VERSION: u32 = 1;
pub const ENGINE_GODOT4: &str = "godot4";
pub const DEFAULT_VENDOR_DIR: &str = "assets/vendor";
/// Refuse authored project files above this size before parsing.
pub const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;

/// `[project]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectSection {
    pub engine: String,
    pub vendor_dir: RelPath,
    pub commit_assets: bool,
}

/// One `[[asset]]`: an asset ID or a handle (`selector`), an optional format and an optional
/// project-relative destination folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub selector: String,
    pub format: Option<String>,
    pub dest: Option<RelPath>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetsToml {
    pub project: ProjectSection,
    pub assets: Vec<Entry>,
}

/// A malformed project file: corrupt data (exit 1), never a usage error.
pub(crate) fn bad(file: &str, msg: impl ToString) -> CatalogError {
    CatalogError::Core(CoreError::Toml {
        file: file.to_owned(),
        msg: msg.to_string(),
    })
}

/// True when `selector` is an asset ID (`ast_...`); otherwise it must be a handle.
pub fn selector_is_id(selector: &str) -> bool {
    selector.starts_with("ast_")
}

/// A selector must be an asset ID or a handle.
pub fn check_selector(selector: &str) -> Result<(), CatalogError> {
    let ok = if selector_is_id(selector) {
        AssetId::from_str(selector).is_ok()
    } else {
        Handle::from_str(selector).is_ok()
    };
    if ok {
        Ok(())
    } else {
        Err(CatalogError::Invalid(format!(
            "{selector:?} is neither an asset ID (ast_xxxxxxxx) nor a handle (pack/alias/name)"
        )))
    }
}

/// Lowercased format, validated as a `FormatId`.
pub fn check_format(format: &str) -> Result<String, CatalogError> {
    FormatId::from_str(format.trim())
        .map(|f| f.to_string())
        .map_err(|e| CatalogError::Invalid(format!("format {format:?}: {e}")))
}

/// A project-relative folder: a valid `RelPath`, never inside `.git` or `.godot` and with no
/// segment named like a control file (`.gitignore`, `.gitattributes`, `.gitmodules`, `.gdignore`,
/// `project.godot`, `*.import`), any segment, any case. The error is a plain message; callers choose the error class.
pub fn parse_project_dir(s: &str) -> Result<RelPath, String> {
    let rel = RelPath::parse(s.trim()).map_err(|e| {
        format!("{s:?} is not a folder inside the project (it must be project-relative, without `..`, a drive or a leading `/`): {e:?}")
    })?;
    for seg in rel.as_str().split('/') {
        let k = seg.to_lowercase();
        if k == ".git" || k == ".godot" {
            return Err(format!(
                "{s:?} is inside {seg}: assets are never written into .git or .godot"
            ));
        }
        if matches!(
            k.as_str(),
            ".gitignore" | ".gitattributes" | ".gitmodules" | ".gdignore" | "project.godot"
        ) || k.ends_with(".import")
        {
            return Err(format!(
                "{s:?} has a folder named {seg}: that name is a git, Godot or Assetarium control file and cannot be a destination folder"
            ));
        }
    }
    Ok(rel)
}

pub(crate) fn file_label(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Read a project file that may not exist, under the size bound.
pub(crate) fn read_text(path: &Path) -> Result<Option<String>, CatalogError> {
    match std::fs::metadata(path) {
        Ok(m) if m.len() > MAX_FILE_BYTES => Err(CatalogError::Core(CoreError::Limit(format!(
            "{} is {} bytes (limit {MAX_FILE_BYTES})",
            path.display(),
            m.len()
        )))),
        Ok(_) => {
            let bytes = std::fs::read(path)?;
            String::from_utf8(bytes)
                .map(Some)
                .map_err(|_| bad(&file_label(path), "not valid UTF-8"))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Refuse a file written by a newer version of this format.
pub(crate) fn check_version(doc: &toml_edit::DocumentMut, file: &str) -> Result<(), CatalogError> {
    match doc.get("assetarium") {
        None => Ok(()),
        Some(item) => match item.as_integer() {
            Some(v) if (0..=i64::from(FORMAT_VERSION)).contains(&v) => Ok(()),
            Some(v) => Err(CatalogError::Core(CoreError::Guard(
                GuardError::NewerFormat {
                    file: file.to_owned(),
                    found: u32::try_from(v).unwrap_or(u32::MAX),
                    supported: FORMAT_VERSION,
                },
            ))),
            None => Err(bad(file, "`assetarium` is not a version number")),
        },
    }
}

fn get_str<'a>(
    t: &'a toml_edit::Table,
    key: &str,
    ctx: &str,
) -> Result<Option<&'a str>, CatalogError> {
    match t.get(key) {
        None => Ok(None),
        Some(i) => i
            .as_str()
            .map(Some)
            .ok_or_else(|| bad(FILE, format!("{ctx}`{key}` must be a string"))),
    }
}

/// Parse and validate `assets.toml` text.
pub fn parse(text: &str) -> Result<AssetsToml, CatalogError> {
    let doc: toml_edit::DocumentMut = text.parse().map_err(|e| bad(FILE, e))?;
    check_version(&doc, FILE)?;

    let mut project = ProjectSection {
        engine: ENGINE_GODOT4.to_owned(),
        vendor_dir: RelPath::parse(DEFAULT_VENDOR_DIR).expect("default vendor_dir is valid"),
        commit_assets: false,
    };
    if let Some(item) = doc.get("project") {
        let t = item
            .as_table_like()
            .ok_or_else(|| bad(FILE, "`project` must be a table"))?;
        if let Some(i) = t.get("engine") {
            let e = i
                .as_str()
                .ok_or_else(|| bad(FILE, "[project] `engine` must be a string"))?;
            if e != ENGINE_GODOT4 {
                return Err(bad(
                    FILE,
                    format!("[project] engine {e:?} is not supported (only {ENGINE_GODOT4:?})"),
                ));
            }
            project.engine = e.to_owned();
        }
        if let Some(i) = t.get("vendor_dir") {
            let s = i
                .as_str()
                .ok_or_else(|| bad(FILE, "[project] `vendor_dir` must be a string"))?;
            project.vendor_dir = parse_project_dir(s)
                .map_err(|m| bad(FILE, format!("[project] vendor_dir: {m}")))?;
        }
        if let Some(i) = t.get("commit_assets") {
            project.commit_assets = i
                .as_bool()
                .ok_or_else(|| bad(FILE, "[project] `commit_assets` must be true or false"))?;
        }
    }

    let mut assets: Vec<Entry> = Vec::new();
    if let Some(item) = doc.get("asset") {
        let aot = item
            .as_array_of_tables()
            .ok_or_else(|| bad(FILE, "`asset` must be written as [[asset]] tables"))?;
        for (n, t) in aot.iter().enumerate() {
            let ctx = format!("[[asset]] #{}: ", n + 1);
            let id = get_str(t, "id", &ctx)?;
            let handle = get_str(t, "handle", &ctx)?;
            let selector = match (id, handle) {
                (Some(i), None) => {
                    if AssetId::from_str(i).is_err() {
                        return Err(bad(FILE, format!("{ctx}`id` {i:?} is not an asset ID")));
                    }
                    i
                }
                (None, Some(h)) => {
                    if Handle::from_str(h).is_err() {
                        return Err(bad(FILE, format!("{ctx}`handle` {h:?} is not a handle")));
                    }
                    h
                }
                _ => {
                    return Err(bad(
                        FILE,
                        format!("{ctx}needs exactly one of `id` or `handle`"),
                    ))
                }
            };
            let format = match get_str(t, "format", &ctx)? {
                Some(f) => Some(
                    FormatId::from_str(f)
                        .map(|f| f.to_string())
                        .map_err(|e| bad(FILE, format!("{ctx}`format` {f:?}: {e}")))?,
                ),
                None => None,
            };
            let dest = match get_str(t, "dest", &ctx)? {
                Some(d) => {
                    Some(parse_project_dir(d).map_err(|m| bad(FILE, format!("{ctx}`dest`: {m}")))?)
                }
                None => None,
            };
            if assets.iter().any(|e| e.selector == selector) {
                return Err(bad(FILE, format!("{ctx}{selector} is listed twice")));
            }
            assets.push(Entry {
                selector: selector.to_owned(),
                format,
                dest,
            });
        }
    }
    Ok(AssetsToml { project, assets })
}

/// Read `assets.toml`; `NotFound` (exit 3) when the project has none.
pub fn read(path: &Path) -> Result<AssetsToml, CatalogError> {
    match read_text(path)? {
        Some(t) => parse(&t),
        None => Err(CatalogError::NotFound(format!(
            "no {FILE} in {}; run `assetarium-cli init` first",
            path.parent()
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        ))),
    }
}

impl AssetsToml {
    /// Merge `entries`: a selector already listed keeps its position and takes the format and
    /// dest the new entry specifies; a new selector is appended. Mirrors [`upsert`].
    pub fn upsert(&mut self, entries: &[Entry]) {
        for e in entries {
            match self.assets.iter_mut().find(|x| x.selector == e.selector) {
                Some(x) => {
                    if e.format.is_some() {
                        x.format.clone_from(&e.format);
                    }
                    if e.dest.is_some() {
                        x.dest.clone_from(&e.dest);
                    }
                }
                None => self.assets.push(e.clone()),
            }
        }
    }
}

/// The text of a fresh `assets.toml`.
pub fn template(engine: &str) -> String {
    format!(
        "assetarium = {FORMAT_VERSION}\n\n[project]\nengine = \"{engine}\"\n\
         vendor_dir = \"{DEFAULT_VENDOR_DIR}\"   # project-relative; kept out of git by the managed .gitignore block\n\
         commit_assets = false                 # true only if every pack used allows committing its files\n"
    )
}

/// Create `assets.toml`; refuses when one exists (exit 5).
pub fn create(path: &Path, engine: &str) -> Result<(), CatalogError> {
    if engine != ENGINE_GODOT4 {
        return Err(CatalogError::Invalid(format!(
            "engine {engine:?} is not supported (only {ENGINE_GODOT4:?})"
        )));
    }
    if std::fs::symlink_metadata(path).is_ok() {
        return Err(CatalogError::Conflict(format!(
            "{} already exists; init never overwrites it",
            path.display()
        )));
    }
    asset_core::lock::compare_then_rename(path, None, template(engine).as_bytes()).map_err(|e| {
        match e {
            CoreError::Guard(GuardError::FileChanged(_)) => CatalogError::Conflict(format!(
                "{} appeared while init was running",
                path.display()
            )),
            other => crate::reader::map_core(other),
        }
    })
}

/// Add or update `[[asset]]` entries with `toml_edit`, keeping comments and layout. Returns
/// whether the file changed. The merge is the same as [`AssetsToml::upsert`].
pub fn upsert(path: &Path, entries: &[Entry]) -> Result<bool, CatalogError> {
    // Validate the current text first: an unusable file is refused and left unchanged.
    read(path)?;
    let ch = yamlio::update_toml(path, |doc| {
        let item = doc
            .entry("asset")
            .or_insert_with(|| toml_edit::Item::ArrayOfTables(toml_edit::ArrayOfTables::new()));
        let Some(aot) = item.as_array_of_tables_mut() else {
            return;
        };
        for e in entries {
            let key = if selector_is_id(&e.selector) {
                "id"
            } else {
                "handle"
            };
            let pos = aot
                .iter()
                .position(|t| t.get(key).and_then(|v| v.as_str()) == Some(e.selector.as_str()));
            let table = match pos {
                Some(i) => aot.get_mut(i).expect("position is in range"),
                None => {
                    let mut t = toml_edit::Table::new();
                    t.insert(key, toml_edit::value(e.selector.as_str()));
                    aot.push(t);
                    aot.iter_mut().last().expect("just pushed")
                }
            };
            if let Some(f) = &e.format {
                yamlio::toml_set(table, "format", toml_edit::Value::from(f.as_str()));
            }
            if let Some(d) = &e.dest {
                yamlio::toml_set(table, "dest", toml_edit::Value::from(d.as_str()));
            }
        }
    })
    .map_err(crate::reader::map_core)?;
    Ok(ch.is_changed())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_defaults_and_entries() {
        let t = parse(
            "assetarium = 1\n[project]\nengine = \"godot4\"\n\n[[asset]]\nid = \"ast_7k3f9q2m\"\nformat = \"gltf\"\ndest = \"assets/props\"\n\n[[asset]]\nhandle = \"kaykit-complete/dungeon/banner_blue\"\n",
        )
        .unwrap();
        assert_eq!(t.project.vendor_dir.as_str(), "assets/vendor");
        assert!(!t.project.commit_assets);
        assert_eq!(t.assets.len(), 2);
        assert_eq!(t.assets[0].format.as_deref(), Some("gltf"));
        assert_eq!(t.assets[0].dest.as_ref().unwrap().as_str(), "assets/props");
        assert_eq!(t.assets[1].dest, None);
    }

    #[test]
    fn refuses_bad_dest_and_double_selectors() {
        for dest in ["../out", "/abs", "C:/x", ".git/x", "a/.GODOT/b", "a/../b"] {
            let text =
                format!("assetarium = 1\n[[asset]]\nid = \"ast_7k3f9q2m\"\ndest = \"{dest}\"\n");
            assert!(parse(&text).is_err(), "{dest}");
        }
        let two =
            "assetarium = 1\n[[asset]]\nid = \"ast_7k3f9q2m\"\n[[asset]]\nid = \"ast_7k3f9q2m\"\n";
        assert!(parse(two).is_err());
        let both = "assetarium = 1\n[[asset]]\nid = \"ast_7k3f9q2m\"\nhandle = \"a-b/c-d/e\"\n";
        assert!(parse(both).is_err());
        assert!(parse("assetarium = 2\n").is_err());
    }
}
