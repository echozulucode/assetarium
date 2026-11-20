//! Licence file detection near a pack root (contract v5 §19.24.3). Owner: WP-71C (core-engineer).
//!
//! Read-only: the pack root and its first-level folders, regular files only, no links, at most 32
//! candidates. File text is untrusted data: it is matched against fixed rules and never followed.

use std::fs;
use std::io::Read;
use std::path::Path;

use crate::dto::{LicenseCandidate, LicenseDetection};

/// Candidates listed at most (§19.24.3).
pub const MAX_CANDIDATES: usize = 32;
/// Bytes of a text file read for matching (§19.24.3).
pub const MAX_TEXT_BYTES: u64 = 256 * 1024;
/// Characters of evidence around a match (§19.24.3).
pub const MAX_EVIDENCE_CHARS: usize = 160;
/// Directory entries looked at per folder (a folder with more is not walked to its end and the
/// detection says `complete: false`).
const MAX_ENTRIES_PER_DIR: usize = 20_000;

/// What a file name makes of a file (§19.24.3 name table).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NameKind {
    License,
    Pdf,
    /// A read-me: a candidate only if its text mentions a licence.
    Readme,
}

fn ext_of(lower: &str) -> &str {
    lower.rsplit_once('.').map_or("", |(_, e)| e)
}

/// `^(licen[cs]e|copying|copyright|eula)([ ._-].*)?$`
fn licence_stem(lower: &str) -> bool {
    ["licence", "license", "copying", "copyright", "eula"]
        .iter()
        .any(|head| {
            lower
                .strip_prefix(head)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '.', '_', '-']))
        })
}

/// `^read[ _-]?me.*\.(txt|md)$`
fn readme_name(lower: &str) -> bool {
    let Some(rest) = lower.strip_prefix("read") else {
        return false;
    };
    let rest = rest.strip_prefix([' ', '_', '-']).unwrap_or(rest);
    rest.starts_with("me") && (lower.ends_with(".txt") || lower.ends_with(".md"))
}

fn name_kind(name: &str) -> Option<NameKind> {
    let lower = name.to_lowercase();
    let ext = ext_of(&lower);
    let named = licence_stem(&lower)
        || ((lower.contains("license") || lower.contains("licence"))
            && matches!(ext, "txt" | "md" | "rtf" | "html" | "htm" | "pdf"));
    if named {
        return Some(if ext == "pdf" {
            NameKind::Pdf
        } else {
            NameKind::License
        });
    }
    readme_name(&lower).then_some(NameKind::Readme)
}

/// The first 256 KiB of a text file, lowercased, whitespace runs collapsed to one space.
fn read_text(path: &Path) -> Option<String> {
    let f = fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    f.take(MAX_TEXT_BYTES).read_to_end(&mut bytes).ok()?;
    Some(normalize_text(&String::from_utf8_lossy(&bytes)))
}

fn normalize_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut space = false;
    for c in raw.chars() {
        if c.is_whitespace() {
            space = true;
            continue;
        }
        if space && !out.is_empty() {
            out.push(' ');
        }
        space = false;
        out.extend(c.to_lowercase());
    }
    out
}

/// A text mentions a licence (the read-me rule).
fn mentions_licence(text: &str) -> bool {
    [
        "license",
        "licence",
        "creative commons",
        "cc0",
        "public domain",
    ]
    .iter()
    .any(|w| text.contains(w))
}

/// The byte offset of the first of `words` in `text`.
fn first_of(text: &str, words: &[&str]) -> Option<usize> {
    words.iter().filter_map(|w| text.find(w)).min()
}

fn none_of(text: &str, words: &[&str]) -> bool {
    !words.iter().any(|w| text.contains(w))
}

/// The SPDX rules of §19.24.3 in order: each rule that matches, with the offset of its match.
fn rule_matches(text: &str) -> Vec<(&'static str, usize)> {
    let mut out = Vec::new();
    if let Some(at) = first_of(
        text,
        &["publicdomain/zero/1.0", "cc0", "creative commons zero"],
    ) {
        if none_of(
            text,
            &[
                "creativecommons.org/licenses/",
                "attribution-",
                "cc by",
                "cc-by",
            ],
        ) {
            out.push(("CC0-1.0", at));
        }
    }
    for (id, ver) in [("CC-BY-4.0", "4.0"), ("CC-BY-3.0", "3.0")] {
        let words = [
            format!("licenses/by/{ver}"),
            format!("attribution {ver} international"),
        ];
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        if let Some(at) = first_of(text, &words) {
            if none_of(text, &["sharealike", "noncommercial", "noderivatives"]) {
                out.push((id, at));
            }
        }
    }
    if let Some(at) = first_of(text, &["licenses/by-sa/4.0", "attribution-sharealike 4.0"]) {
        out.push(("CC-BY-SA-4.0", at));
    }
    let grant = "permission is hereby granted, free of charge";
    let notice = "the above copyright notice and this permission notice shall be included";
    if let (Some(at), Some(_)) = (text.find(grant), text.find(notice)) {
        out.push(("MIT", at));
    }
    if let (Some(at), Some(_)) = (text.find("sil open font license"), text.find("version 1.1")) {
        out.push(("OFL-1.1", at));
    }
    out
}

/// At most 160 characters of `text` around byte `at`, control characters removed.
fn evidence(text: &str, at: usize) -> String {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let centre = chars.partition_point(|(i, _)| *i < at);
    let start = centre.saturating_sub(MAX_EVIDENCE_CHARS / 4);
    chars[start..]
        .iter()
        .map(|(_, c)| *c)
        .filter(|c| !c.is_control())
        .take(MAX_EVIDENCE_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// What one file's text suggests: `Ok(Some((id, evidence)))`, `Ok(None)` when no rule matches,
/// `Err(evidence)` when two different rules match (no suggestion; the detection is ambiguous).
type Suggestion = Result<Option<(&'static str, String)>, String>;

fn suggest(text: &str) -> Suggestion {
    match rule_matches(text).as_slice() {
        [] => Ok(None),
        [(id, at)] => Ok(Some((id, evidence(text, *at)))),
        [(_, at), ..] => Err(evidence(text, *at)),
    }
}

/// Files (regular, not links) and folders (not links) directly in `dir`, each sorted by name, and
/// whether the listing was read to its end.
type DirListing = (Vec<(String, u64)>, Vec<String>, bool);

fn list_dir(dir: &Path) -> DirListing {
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    let Ok(rd) = fs::read_dir(dir) else {
        return (files, dirs, true);
    };
    let mut complete = true;
    for (n, e) in rd.flatten().enumerate() {
        if n >= MAX_ENTRIES_PER_DIR {
            complete = false;
            break;
        }
        let Some(name) = e.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        // `symlink_metadata`: a link (to a file or a folder) is never followed.
        let Ok(md) = fs::symlink_metadata(e.path()) else {
            continue;
        };
        if md.is_file() {
            files.push((name, md.len()));
        } else if md.is_dir() {
            dirs.push(name);
        }
    }
    files.sort();
    dirs.sort();
    (files, dirs, complete)
}

/// Combine per-candidate suggestions: one id when every suggesting candidate agrees and no file
/// matched two rules; otherwise ambiguous with none.
fn finish(candidates: Vec<LicenseCandidate>, double: bool, complete: bool) -> LicenseDetection {
    let mut ids: Vec<&str> = candidates
        .iter()
        .filter_map(|c| c.suggested.as_deref())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let ambiguous = double || ids.len() > 1;
    let (suggested, suggested_file) = match ids.as_slice() {
        [id] if !ambiguous => (
            Some((*id).to_owned()),
            candidates
                .iter()
                .find(|c| c.suggested.as_deref() == Some(*id))
                .map(|c| c.path.clone()),
        ),
        _ => (None, None),
    };
    LicenseDetection {
        candidates,
        suggested,
        suggested_file,
        ambiguous,
        complete,
    }
}

/// Licence files under `root` (depth <= 1) and the SPDX id their text suggests, if unambiguous
/// (§19.24.3).
pub fn detect(root: &Path) -> LicenseDetection {
    let (root_files, dirs, mut complete) = list_dir(root);
    // Root first (by name), then each first-level folder (by name), its files by name.
    let mut places: Vec<(String, String, u64)> = root_files
        .into_iter()
        .map(|(n, b)| (n.clone(), n, b))
        .collect();
    for d in &dirs {
        let (files, _, ok) = list_dir(&root.join(d));
        complete &= ok;
        places.extend(files.into_iter().map(|(n, b)| (format!("{d}/{n}"), n, b)));
    }
    let mut candidates = Vec::new();
    let mut double = false;
    for (rel, name, bytes) in places {
        let Some(kind) = name_kind(&name) else {
            continue;
        };
        if candidates.len() >= MAX_CANDIDATES {
            complete = false;
            break;
        }
        let path = rel.split('/').fold(root.to_path_buf(), |p, s| p.join(s));
        let mut c = LicenseCandidate {
            path: rel,
            bytes,
            kind: match kind {
                NameKind::License => "license",
                NameKind::Pdf => "pdf",
                NameKind::Readme => "readme",
            }
            .to_owned(),
            suggested: None,
            evidence: None,
        };
        if kind != NameKind::Pdf {
            let Some(text) = read_text(&path) else {
                // Unreadable: a licence file by name is still listed, a read-me is not.
                if kind == NameKind::License {
                    candidates.push(c);
                }
                continue;
            };
            if kind == NameKind::Readme && !mentions_licence(&text) {
                continue;
            }
            match suggest(&text) {
                Ok(Some((id, ev))) => {
                    c.suggested = Some(id.to_owned());
                    c.evidence = Some(ev);
                }
                Ok(None) => {}
                Err(ev) => {
                    double = true;
                    c.evidence = Some(ev);
                }
            }
        }
        candidates.push(c);
    }
    finish(candidates, double, complete)
}

/// Licence file candidates among pack-relative `(path, bytes)` names (a listing: no bytes to
/// read). Depth <= 1, names only: kinds `license` and `pdf`, never a suggestion (§19.24.3).
pub fn detect_names<'a>(files: impl IntoIterator<Item = (&'a str, u64)>) -> LicenseDetection {
    let mut found: Vec<(usize, String, u64, NameKind)> = files
        .into_iter()
        .filter_map(|(path, bytes)| {
            let depth = path.matches('/').count();
            if depth > 1 {
                return None;
            }
            let name = path.rsplit('/').next().unwrap_or(path);
            match name_kind(name)? {
                NameKind::Readme => None,
                k => Some((depth, path.to_owned(), bytes, k)),
            }
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let complete = found.len() <= MAX_CANDIDATES;
    let candidates = found
        .into_iter()
        .take(MAX_CANDIDATES)
        .map(|(_, path, bytes, k)| LicenseCandidate {
            path,
            bytes,
            kind: if k == NameKind::Pdf { "pdf" } else { "license" }.to_owned(),
            suggested: None,
            evidence: None,
        })
        .collect();
    LicenseDetection {
        candidates,
        suggested: None,
        suggested_file: None,
        ambiguous: false,
        complete,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for (n, k) in [
            ("License.txt", Some(NameKind::License)),
            ("LICENSE", Some(NameKind::License)),
            ("licence-cc0.md", Some(NameKind::License)),
            ("COPYING", Some(NameKind::License)),
            ("EULA.rtf", Some(NameKind::License)),
            ("eula_v2", Some(NameKind::License)),
            ("Asset License.pdf", Some(NameKind::Pdf)),
            ("my_license_notes.html", Some(NameKind::License)),
            ("license.pdf", Some(NameKind::Pdf)),
            ("README.txt", Some(NameKind::Readme)),
            ("Read_Me first.md", Some(NameKind::Readme)),
            ("readme", None),
            ("licenses.png", None),
            ("licensed", None),
            ("copyrights.txt", None),
            ("unlicense.json", None),
        ] {
            assert_eq!(name_kind(n), k, "{n}");
        }
    }

    #[test]
    fn rules() {
        let s = |t: &str| suggest(&normalize_text(t)).map(|o| o.map(|(id, _)| id));
        assert_eq!(
            s("CC0 1.0 Universal\nhttps://creativecommons.org/publicdomain/zero/1.0/"),
            Ok(Some("CC0-1.0"))
        );
        assert_eq!(
            s("License: (Creative Commons Zero, CC0)"),
            Ok(Some("CC0-1.0"))
        );
        assert_eq!(
            s("Attribution 4.0 International https://creativecommons.org/licenses/by/4.0/"),
            Ok(Some("CC-BY-4.0"))
        );
        assert_eq!(
            s("Attribution-ShareAlike 4.0 International"),
            Ok(Some("CC-BY-SA-4.0"))
        );
        assert_eq!(
            s(
                "Permission is hereby granted, free of charge, to any person ... The above \
               copyright notice and this permission notice shall be included in all copies"
            ),
            Ok(Some("MIT"))
        );
        assert_eq!(
            s("SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007"),
            Ok(Some("OFL-1.1"))
        );
        assert_eq!(s("You may use these in commercial games."), Ok(None));
        // CC0 wording beside a CC-BY link: the CC0 rule is off, the CC-BY one matches.
        assert_eq!(
            s("cc0 or https://creativecommons.org/licenses/by/4.0/"),
            Ok(Some("CC-BY-4.0"))
        );
        // Two different rules in one file: none.
        assert!(s("cc0. Also SIL Open Font License, Version 1.1").is_err());
    }

    #[test]
    fn evidence_is_bounded_and_clean() {
        let text = normalize_text(&format!("{}\u{7}CC0{}", "x".repeat(500), "y".repeat(500)));
        let at = text.find("cc0").unwrap();
        let e = evidence(&text, at);
        assert!(e.chars().count() <= MAX_EVIDENCE_CHARS);
        assert!(e.contains("cc0"));
        assert!(!e.chars().any(char::is_control));
    }

    #[test]
    fn names_only_for_a_listing() {
        let d = detect_names([
            ("Models/a.glb", 10),
            ("License.txt", 5),
            ("Docs/License.pdf", 7),
            ("Docs/deep/LICENSE", 1),
            ("README.md", 3),
        ]);
        let got: Vec<(&str, &str)> = d
            .candidates
            .iter()
            .map(|c| (c.path.as_str(), c.kind.as_str()))
            .collect();
        assert_eq!(
            got,
            vec![("License.txt", "license"), ("Docs/License.pdf", "pdf")]
        );
        assert!(d.suggested.is_none() && !d.ambiguous && d.complete);
    }
}
