//! Project import: the managed `.gitignore` block. Owner: WP-22. Contract: implementation-plan §11.
//!
//! Unless `commit_assets = true`, `sync` keeps this block in `<project>/.gitignore`:
//!
//! ```text
//! # >>> assetarium (managed)
//! /assets/vendor/
//! /assets/props/banner_blue.gltf
//! # <<< assetarium
//! ```
//!
//! The whole `vendor_dir` is one entry; files placed by `dest` are one root-anchored line each.
//! Names are escaped so a pack folder such as `fantasy_ [version 2.0]` or `#01 (1)` is matched
//! literally. Everything outside the markers is left byte for byte as it was.

use std::path::Path;

use asset_core::lock::compare_then_rename;
use asset_core::types::BlobHash;
use asset_core::RelPath;

use crate::project::toml::read_text;
use crate::CatalogError;

pub const FILE: &str = ".gitignore";
pub const BEGIN: &str = "# >>> assetarium (managed)";
pub const END: &str = "# <<< assetarium";

/// Escape gitignore metacharacters with a backslash: `[ ] * ? ! #` and the backslash itself
/// (anywhere, which also covers a leading `#` or `!`), and every trailing space.
pub fn escape(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 8);
    for c in path.chars() {
        if matches!(c, '\\' | '[' | ']' | '*' | '?' | '!' | '#') {
            out.push('\\');
        }
        out.push(c);
    }
    let trailing = out.len() - out.trim_end_matches(' ').len();
    if trailing > 0 {
        out.truncate(out.len() - trailing);
        for _ in 0..trailing {
            out.push_str("\\ ");
        }
    }
    out
}

fn under(dir: &RelPath, file: &RelPath) -> bool {
    let d = dir.key();
    let f = file.key();
    f.len() > d.len() && f.starts_with(&d) && f.as_bytes()[d.len()] == b'/'
}

/// The lines between the markers: the whole `vendor_dir`, then each `dest` file (sorted, unique,
/// not already inside the vendor folder).
pub fn expected_lines<'a>(
    vendor: &RelPath,
    dest_files: impl IntoIterator<Item = &'a RelPath>,
) -> Vec<String> {
    let mut lines = vec![format!("/{}/", escape(vendor.as_str()))];
    let mut files: Vec<&RelPath> = dest_files
        .into_iter()
        .filter(|f| !under(vendor, f))
        .collect();
    files.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    files.dedup();
    for f in files {
        lines.push(format!("/{}", escape(f.as_str())));
    }
    lines
}

fn eol_of(text: &str) -> &'static str {
    if text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

/// Position of the block (marker lines inclusive), or `None`. An unmatched, repeated or
/// reversed marker is refused: the block is never guessed at.
fn locate(lines: &[&str]) -> Result<Option<(usize, usize)>, CatalogError> {
    let begins: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.trim_end() == BEGIN)
        .map(|(i, _)| i)
        .collect();
    let ends: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.trim_end() == END)
        .map(|(i, _)| i)
        .collect();
    match (begins.as_slice(), ends.as_slice()) {
        ([], []) => Ok(None),
        ([b], [e]) if b < e => Ok(Some((*b, *e))),
        _ => Err(CatalogError::Conflict(format!(
            "the managed block in {FILE} is damaged (markers `{BEGIN}` and `{END}` must appear once each, in order); fix or remove it by hand"
        ))),
    }
}

/// The lines inside the managed block, if there is one.
pub fn find_block(text: &str) -> Result<Option<Vec<String>>, CatalogError> {
    let lines: Vec<&str> = text.lines().collect();
    Ok(locate(&lines)?.map(|(b, e)| lines[b + 1..e].iter().map(|s| (*s).to_owned()).collect()))
}

/// `text` with the block replaced by `block` (inserted at the end when absent) or removed when
/// `block` is `None`. Other lines and the line ending style are kept.
pub fn with_block(text: &str, block: Option<&[String]>) -> Result<String, CatalogError> {
    let eol = eol_of(text);
    let mut lines: Vec<&str> = text.lines().collect();
    let ends_with_newline = text.is_empty() || text.ends_with('\n');
    let found = locate(&lines)?;
    let mut new_block: Vec<&str> = Vec::new();
    if let Some(b) = block {
        new_block.push(BEGIN);
        new_block.extend(b.iter().map(String::as_str));
        new_block.push(END);
    }
    match (found, block.is_some()) {
        (Some((b, e)), true) => {
            lines.splice(b..=e, new_block);
        }
        (Some((b, e)), false) => {
            lines.drain(b..=e);
            // Drop the blank separator that insertion added, when the block was last.
            if b == lines.len() && b > 0 && lines[b - 1].trim().is_empty() {
                lines.pop();
            }
        }
        (None, true) => {
            if !lines.is_empty() && !lines.last().is_some_and(|l| l.trim().is_empty()) {
                lines.push("");
            }
            lines.extend(new_block);
        }
        (None, false) => return Ok(text.to_owned()),
    }
    let mut out = lines.join(eol);
    if !lines.is_empty() && (ends_with_newline || found.is_none()) {
        out.push_str(eol);
    }
    Ok(out)
}

/// How `<project>/.gitignore` stands against what the lock requires.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// The block is as required (or absent when none is required).
    Ok,
    /// A block is required and there is none.
    Missing,
    /// The block exists but its lines differ.
    Mismatch,
    /// A block exists but none is required.
    Unexpected,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Ok => "ok",
            Status::Missing => "missing",
            Status::Mismatch => "mismatch",
            Status::Unexpected => "unexpected",
        }
    }
}

fn refuse_link(path: &Path) -> Result<(), CatalogError> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => Err(CatalogError::Denied(format!(
            "{} is a link; the managed block is never written through a link",
            path.display()
        ))),
        _ => Ok(()),
    }
}

/// Compare the project's `.gitignore` with `required` (`None` = no block wanted). Reads only.
pub fn status(project: &Path, required: Option<&[String]>) -> Result<Status, CatalogError> {
    let path = project.join(FILE);
    let text = read_text(&path)?.unwrap_or_default();
    let have = find_block(&text)?;
    Ok(match (have, required) {
        (None, None) => Status::Ok,
        (None, Some(_)) => Status::Missing,
        (Some(_), None) => Status::Unexpected,
        (Some(h), Some(r)) => {
            if h == r {
                Status::Ok
            } else {
                Status::Mismatch
            }
        }
    })
}

/// Bring the block in line with `required`. Compare-then-rename; returns whether the file changed.
pub fn update_file(project: &Path, required: Option<&[String]>) -> Result<bool, CatalogError> {
    let path = project.join(FILE);
    refuse_link(&path)?;
    let existing = read_text(&path)?;
    let text = existing.clone().unwrap_or_default();
    let new = with_block(&text, required)?;
    if new == text {
        return Ok(false);
    }
    if existing.is_none() && new.is_empty() {
        return Ok(false);
    }
    let expected = existing.as_ref().map(|t| BlobHash::of(t.as_bytes()));
    compare_then_rename(&path, expected, new.as_bytes()).map_err(|e| match e {
        asset_core::CoreError::Guard(asset_core::error::GuardError::FileChanged(_)) => {
            CatalogError::Conflict(format!(
                "{FILE} changed while syncing; run the command again"
            ))
        }
        other => crate::reader::map_core(other),
    })?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_metacharacters_and_trailing_spaces() {
        assert_eq!(
            escape("a/fantasy_ [version 2.0]/x.png"),
            "a/fantasy_ \\[version 2.0\\]/x.png"
        );
        assert_eq!(escape("#01 (1)/y.png"), "\\#01 (1)/y.png");
        assert_eq!(escape("!bang*.png?"), "\\!bang\\*.png\\?");
        assert_eq!(escape("back\\slash"), "back\\\\slash");
        assert_eq!(escape("x  "), "x\\ \\ ");
    }

    #[test]
    fn block_insert_replace_remove_keep_other_lines() {
        let b1 = vec!["/assets/vendor/".to_owned()];
        let t = with_block("node_modules/\n", Some(&b1)).unwrap();
        assert_eq!(
            t,
            "node_modules/\n\n# >>> assetarium (managed)\n/assets/vendor/\n# <<< assetarium\n"
        );
        let b2 = vec!["/assets/vendor/".to_owned(), "/x".to_owned()];
        let t2 = with_block(&t, Some(&b2)).unwrap();
        assert!(t2.contains("/x\n# <<<"));
        assert_eq!(find_block(&t2).unwrap().unwrap(), b2);
        assert_eq!(with_block(&t2, None).unwrap(), "node_modules/\n");
        assert_eq!(
            with_block("a\r\nb\r\n", Some(&b1))
                .unwrap()
                .matches("\r\n")
                .count(),
            6
        );
        assert_eq!(with_block("", None).unwrap(), "");
    }

    #[test]
    fn damaged_markers_are_refused() {
        assert!(find_block("# >>> assetarium (managed)\n/x\n").is_err());
        assert!(find_block("# <<< assetarium\n# >>> assetarium (managed)\n").is_err());
    }

    #[test]
    fn dest_files_under_vendor_are_not_repeated() {
        let v = RelPath::parse("assets/vendor").unwrap();
        let a = RelPath::parse("assets/vendor/p/x.png").unwrap();
        let b = RelPath::parse("assets/props/#01 (1)/y.png").unwrap();
        let l = expected_lines(&v, [&a, &b]);
        assert_eq!(l, vec!["/assets/vendor/", "/assets/props/\\#01 (1)/y.png"]);
    }
}
