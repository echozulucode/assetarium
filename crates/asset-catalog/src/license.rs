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

/// A licence file's words ([`read_text`]) and whether it was an RTF or HTML document (the CC0
/// guard of contract v5 §19.25.9 item 4 treats those more strictly).
struct Text {
    words: String,
    markup: bool,
}

/// The first 256 KiB of a text file as plain text ([`plain_text_of`]), lowercased, whitespace runs
/// collapsed to one space.
fn read_text(path: &Path, ext: &str) -> Option<Text> {
    let f = fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    f.take(MAX_TEXT_BYTES).read_to_end(&mut bytes).ok()?;
    let (plain, markup) = plain_text_of(&String::from_utf8_lossy(&bytes), ext);
    Some(Text {
        words: normalize_text(&plain),
        markup,
    })
}

/// [`plain_text_of`] without the markup flag.
#[cfg(test)]
fn plain_text(raw: &str, ext: &str) -> String {
    plain_text_of(raw, ext).0
}

/// The words of a licence file without its markup (FE-7 M3): an RTF file without control words,
/// ignorable destinations and picture data; an HTML file without tags, comments, `<style>` and
/// `<script>` (link targets kept as words); and in any file, runs of 32 or more hex digits
/// (embedded binary) dropped. Linear in the input, which is at most 256 KiB. The flag says the
/// file was read as RTF or HTML (§19.25.9 item 4).
fn plain_text_of(raw: &str, ext: &str) -> (String, bool) {
    let head = raw.trim_start_matches('\u{feff}').trim_start();
    let head_lower: String = head
        .chars()
        .take(512)
        .collect::<String>()
        .to_ascii_lowercase();
    let (text, markup) = if head.starts_with("{\\rtf") {
        (rtf_text(raw), true)
    } else if matches!(ext, "html" | "htm" | "xhtml")
        || head_lower.starts_with("<!doctype html")
        || head_lower.starts_with("<html")
        || head_lower.starts_with("<?xml") && head_lower.contains("<html")
    {
        (html_text(raw), true)
    } else {
        (raw.to_owned(), false)
    };
    (drop_hex_runs(&text), markup)
}

/// RTF destinations whose content is not document text.
const RTF_SKIP: &[&str] = &[
    "pict",
    "shppict",
    "nonshppict",
    "object",
    "objdata",
    "fonttbl",
    "colortbl",
    "stylesheet",
    "listtable",
    "listoverridetable",
    "info",
    "themedata",
    "colorschememapping",
    "datastore",
    "latentstyles",
    "rsidtbl",
    "xmlnstbl",
    "generator",
    "filetbl",
    "revtbl",
    "pgdsctbl",
];

/// The text of an RTF document: control words and symbols removed, `\'hh` decoded as Latin-1,
/// paragraph and tab words as spaces, and the groups of [`RTF_SKIP`] destinations and of `{\*`
/// ignorable destinations skipped whole (with their picture hex). `\binN` data is skipped.
fn rtf_text(raw: &str) -> String {
    let b: Vec<char> = raw.chars().collect();
    let n = b.len();
    let mut out = String::with_capacity(n / 2);
    let mut depth = 0usize;
    // Skip everything while inside the group opened at this depth.
    let mut skip: Option<usize> = None;
    let mut group_start = false;
    let mut i = 0;
    while i < n {
        let c = b[i];
        match c {
            '{' => {
                depth += 1;
                group_start = true;
                i += 1;
            }
            '}' => {
                if skip == Some(depth) {
                    skip = None;
                }
                depth = depth.saturating_sub(1);
                group_start = false;
                i += 1;
            }
            '\\' => {
                let Some(&d) = b.get(i + 1) else { break };
                let at_start = group_start;
                group_start = false;
                if d.is_ascii_alphabetic() {
                    let mut j = i + 1;
                    while j < n && j - i <= 32 && b[j].is_ascii_alphabetic() {
                        j += 1;
                    }
                    let word: String = b[i + 1..j].iter().collect();
                    let num_start = j;
                    if j < n && b[j] == '-' {
                        j += 1;
                    }
                    while j < n && j - num_start <= 10 && b[j].is_ascii_digit() {
                        j += 1;
                    }
                    let num: Option<usize> = b[num_start..j]
                        .iter()
                        .collect::<String>()
                        .parse::<i64>()
                        .ok()
                        .map(|v| v.max(0) as usize);
                    if j < n && b[j] == ' ' {
                        j += 1;
                    }
                    if at_start && skip.is_none() && RTF_SKIP.contains(&word.as_str()) {
                        skip = Some(depth);
                    }
                    if word == "bin" {
                        j = j.saturating_add(num.unwrap_or(0)).min(n);
                    } else if skip.is_none()
                        && matches!(
                            word.as_str(),
                            "par" | "line" | "tab" | "sect" | "page" | "cell" | "row" | "emspace"
                        )
                    {
                        out.push(' ');
                    }
                    i = j;
                } else if d == '\'' {
                    let hex: String = b.iter().skip(i + 2).take(2).collect();
                    if let Ok(v) = u8::from_str_radix(&hex, 16) {
                        if skip.is_none() {
                            out.push(char::from(v));
                        }
                    }
                    i += 4;
                } else if d == '*' {
                    if at_start && skip.is_none() {
                        skip = Some(depth);
                    }
                    i += 2;
                } else {
                    if skip.is_none() {
                        match d {
                            '\\' | '{' | '}' => out.push(d),
                            '~' | '\n' | '\r' => out.push(' '),
                            _ => {}
                        }
                    }
                    i += 2;
                }
            }
            // Line breaks in RTF source are not text.
            '\n' | '\r' => i += 1,
            _ => {
                group_start = false;
                if skip.is_none() {
                    out.push(c);
                }
                i += 1;
            }
        }
    }
    out
}

/// The text of an HTML document: comments, `<script>`, `<style>` and every tag (with its
/// attributes and inline CSS) replaced by a space; the `href` of a tag is kept as a word, so a
/// licence link still counts. `&nbsp;`, `&amp;`, `&lt;`, `&gt;`, `&quot;` and `&#39;` decoded.
fn html_text(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    let (lb, n) = (lower.as_bytes(), raw.len());
    let mut out = String::with_capacity(n / 2);
    let mut i = 0;
    let mut run = 0;
    let find_from = |from: usize, pat: &str| {
        lower
            .get(from..)
            .and_then(|t| t.find(pat))
            .map(|k| from + k)
    };
    while i < n {
        match lb[i] {
            b'<' => {
                out.push_str(&raw[run..i]);
                let end = if lower[i..].starts_with("<!--") {
                    find_from(i + 4, "-->").map_or(n, |k| k + 3)
                } else if let Some(el) = ["script", "style"].iter().find(|el| {
                    lower[i + 1..].starts_with(**el)
                        && !lb
                            .get(i + 1 + el.len())
                            .is_some_and(|c| c.is_ascii_alphanumeric())
                }) {
                    find_from(i + 1, &format!("</{el}"))
                        .and_then(|k| find_from(k, ">"))
                        .map_or(n, |k| k + 1)
                } else {
                    let close = find_from(i + 1, ">").map_or(n, |k| k + 1);
                    // Keep link targets: `href="..."`, `href='...'` or `href=...`.
                    let tag = &lower[i..close];
                    let mut from = 0;
                    while let Some(k) = tag[from..].find("href=") {
                        let v = from + k + 5;
                        let rest = &raw[i + v..close];
                        let (q, body) = match rest.chars().next() {
                            Some(q @ ('"' | '\'')) => (Some(q), &rest[1..]),
                            _ => (None, rest),
                        };
                        let stop = body
                            .find(|c: char| match q {
                                Some(q) => c == q,
                                None => c.is_whitespace() || c == '>',
                            })
                            .unwrap_or(body.len());
                        out.push(' ');
                        out.push_str(&body[..stop]);
                        from = v;
                    }
                    close
                };
                out.push(' ');
                i = end;
                run = end;
            }
            b'&' => {
                out.push_str(&raw[run..i]);
                let ent = [
                    ("&nbsp;", " "),
                    ("&amp;", "&"),
                    ("&lt;", "<"),
                    ("&gt;", ">"),
                    ("&quot;", "\""),
                    ("&#39;", "'"),
                ]
                .iter()
                .find(|(e, _)| lower[i..].starts_with(*e));
                match ent {
                    Some((e, v)) => {
                        out.push_str(v);
                        i += e.len();
                    }
                    None => {
                        out.push('&');
                        i += 1;
                    }
                }
                run = i;
            }
            _ => i += 1,
        }
    }
    out.push_str(&raw[run.min(n)..]);
    out
}

/// `text` without runs of 32 or more ASCII hex digits (embedded binary such as RTF picture data
/// outside a recognised group); each run becomes one space.
fn drop_hex_runs(text: &str) -> String {
    const MIN_RUN: usize = 32;
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let (mut i, mut run) = (0, 0);
    while i < b.len() {
        if b[i].is_ascii_hexdigit() {
            let mut j = i;
            // Line breaks inside a blob (RTF wraps picture data) count as part of it.
            while j < b.len() && (b[j].is_ascii_hexdigit() || b[j] == b'\n' || b[j] == b'\r') {
                j += 1;
            }
            let digits = b[i..j].iter().filter(|c| c.is_ascii_hexdigit()).count();
            if digits >= MIN_RUN {
                out.push_str(&text[run..i]);
                out.push(' ');
                run = j;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out.push_str(&text[run..]);
    out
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
    .any(|w| find_word(text, w).is_some())
}

/// The byte offset of the first occurrence of `word` in `text` that stands as a word (FE-7 M3):
/// where `word` starts with a letter or digit, the character before is not one, and where it
/// ends with one, the character after is not one. So `cc0` matches in `(cc0)`, `cc0 1.0` and
/// `cc0-1.0`, never inside `#fcc0cb` or a run of hex.
fn find_word(text: &str, word: &str) -> Option<usize> {
    let alnum = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric());
    let check_before = alnum(word.chars().next());
    let check_after = alnum(word.chars().next_back());
    let mut from = 0;
    while let Some(k) = text.get(from..).and_then(|t| t.find(word)) {
        let at = from + k;
        let end = at + word.len();
        let ok_before = !check_before || !alnum(text[..at].chars().next_back());
        let ok_after = !check_after || !alnum(text[end..].chars().next());
        if ok_before && ok_after {
            return Some(at);
        }
        from = at + word.chars().next().map_or(1, char::len_utf8);
    }
    None
}

/// Every byte offset where `word` stands as a word in `text` ([`find_word`]), in order.
fn word_positions<'t>(text: &'t str, word: &'t str) -> impl Iterator<Item = usize> + 't {
    let mut from = 0;
    std::iter::from_fn(move || {
        let at = from + find_word(text.get(from..)?, word)?;
        from = at + word.len();
        Some(at)
    })
}

/// Words that negate a `cc0` up to 3 words after them (contract v5 §19.25.9 item 4); `is not`
/// is covered by `not`.
const NEGATIONS: &[&str] = &["not", "no", "isn't", "non"];

/// The `cc0` at `at` is negated: one of the 3 words before it, within its sentence, is a
/// [`NEGATIONS`] word (`this pack is not cc0`, `non-cc0`). A sentence ends at `.`, `!`, `?` or
/// `;` followed by a space, so `No attribution required. CC0 1.0` is not negated.
fn negated(text: &str, at: usize) -> bool {
    let before = &text[..at];
    let start = [". ", "! ", "? ", "; "]
        .iter()
        .filter_map(|p| before.rfind(p).map(|k| k + p.len()))
        .max()
        .unwrap_or(0);
    before[start..]
        .split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '\u{2019}'))
        .filter(|w| !w.is_empty())
        .rev()
        .take(3)
        .any(|w| NEGATIONS.contains(&w.replace('\u{2019}', "'").as_str()))
}

/// The `cc0` at `at` sits inside a URL (`scheme://…` or `www.…`, up to the next space, quote,
/// bracket or `>`) that is not a `creativecommons.org/publicdomain/zero/` one: a link target such
/// as `https://example.invalid/shop/cc0-alternatives` says nothing of the licence. The text of a
/// Markdown link (`[CC0](…)`) is not inside the URL.
fn in_foreign_url(text: &str, at: usize) -> bool {
    let start = text[..at].rfind(char::is_whitespace).map_or(0, |k| k + 1);
    let end = text[at..]
        .find(char::is_whitespace)
        .map_or(text.len(), |k| at + k);
    let (token, rel) = (&text[start..end], at - start);
    let scheme = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.');
    let stop = |c: char| matches!(c, '"' | '\'' | '(' | ')' | '[' | ']' | '<' | '>');
    // Where each URL of the token starts: its scheme before a `://`, or a `www.`.
    let schemes = token.match_indices("://").map(|(k, _)| {
        token[..k]
            .char_indices()
            .rev()
            .take_while(|(_, c)| scheme(*c))
            .last()
            .map_or(k, |(j, _)| j)
    });
    let wwws = token.match_indices("www.").map(|(k, _)| k);
    schemes.chain(wwws).any(|u0| {
        let u1 = token[u0..].find(stop).map_or(token.len(), |k| u0 + k);
        (u0..u1).contains(&rel) && !token[u0..u1].contains("creativecommons.org/publicdomain/zero/")
    })
}

/// Where the text is CC0 evidence (contract v5 §19.24.3 with the guard of §19.25.9 item 4): the
/// first `publicdomain/zero/1.0` or `creative commons zero`, or the first bare `cc0` that counts.
/// A bare `cc0` does not count when it is negated ([`negated`]) or inside a foreign URL
/// ([`in_foreign_url`]); in an RTF or HTML file (`markup`) none counts unless the file also has
/// the `publicdomain/zero/` URL, `creative commons zero` or `public domain`.
fn cc0_at(text: &str, markup: bool) -> Option<usize> {
    let strong = first_of(text, &["publicdomain/zero/1.0", "creative commons zero"]);
    let markup_ok = !markup
        || strong.is_some()
        || text.contains("publicdomain/zero/")
        || find_word(text, "public domain").is_some();
    let bare = markup_ok
        .then(|| {
            word_positions(text, "cc0").find(|&at| !negated(text, at) && !in_foreign_url(text, at))
        })
        .flatten();
    match (strong, bare) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// The byte offset of the first of `words` in `text` (each as a word, [`find_word`]).
fn first_of(text: &str, words: &[&str]) -> Option<usize> {
    words.iter().filter_map(|w| find_word(text, w)).min()
}

fn none_of(text: &str, words: &[&str]) -> bool {
    !words.iter().any(|w| find_word(text, w).is_some())
}

/// The SPDX rules of §19.24.3 in order: each rule that matches, with the offset of its match.
fn rule_matches(text: &str, markup: bool) -> Vec<(&'static str, usize)> {
    let mut out = Vec::new();
    if let Some(at) = cc0_at(text, markup) {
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
    if let (Some(at), Some(_)) = (find_word(text, grant), find_word(text, notice)) {
        out.push(("MIT", at));
    }
    if let (Some(at), Some(_)) = (
        find_word(text, "sil open font license"),
        find_word(text, "version 1.1"),
    ) {
        out.push(("OFL-1.1", at));
    }
    out
}

/// At most 160 characters of `text` around byte `at`, without controls, bidi and other format
/// characters ([`asset_core::facts::is_unprintable`], FE-7 L10).
fn evidence(text: &str, at: usize) -> String {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let centre = chars.partition_point(|(i, _)| *i < at);
    let start = centre.saturating_sub(MAX_EVIDENCE_CHARS / 4);
    chars[start..]
        .iter()
        .map(|(_, c)| *c)
        .filter(|c| !asset_core::facts::is_unprintable(*c))
        .take(MAX_EVIDENCE_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// What one file's text suggests: `Ok(Some((id, evidence)))`, `Ok(None)` when no rule matches,
/// `Err(evidence)` when two different rules match (no suggestion; the detection is ambiguous).
type Suggestion = Result<Option<(&'static str, String)>, String>;

fn suggest(text: &str, markup: bool) -> Suggestion {
    match rule_matches(text, markup).as_slice() {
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
            let Some(text) = read_text(&path, ext_of(&name.to_lowercase())) else {
                // Unreadable: a licence file by name is still listed, a read-me is not.
                if kind == NameKind::License {
                    candidates.push(c);
                }
                continue;
            };
            if kind == NameKind::Readme && !mentions_licence(&text.words) {
                continue;
            }
            match suggest(&text.words, text.markup) {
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
        let s = |t: &str| suggest(&normalize_text(t), false).map(|o| o.map(|(id, _)| id));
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

    /// A synthetic commercial EULA in RTF with an embedded picture whose hex data contains
    /// `cc0` (several times, and once as a line of its own), and a font table.
    fn rtf_eula() -> String {
        let mut hex = String::new();
        for k in 0..400u32 {
            hex.push_str(&format!(
                "{:08x}fcc0a1{:04x}cc0",
                k.wrapping_mul(2654435761),
                k
            ));
            if k % 4 == 3 {
                hex.push('\n');
            }
        }
        hex.push_str("\ncc0\n");
        format!(
            "{{\\rtf1\\ansi\\deff0{{\\fonttbl{{\\f0 Cc0 Sans;}}}}{{\\colortbl;\\red204\\green192\\blue0;}}\n\
             {{\\*\\generator Writer cc0;}}\\pard\\b END USER LICENCE AGREEMENT\\b0\\par\n\
             {{\\pict\\pngblip\\picw64\\pich64 {hex}}}\\par\n\
             This is a commercial licence. You may not redistribute the assets.\\par\n\
             {{\\*\\shppict{{\\pict\\wmetafile8 0100cc0 {hex}}}}}\n\
             Copyright \\'a9 2026 Example Studio.\\par}}"
        )
    }

    /// FE-7 M3: markup and binary in a commercial licence never suggest CC0.
    #[test]
    fn cc0_only_as_a_word_in_plain_text() {
        let s = |raw: &str, ext: &str| {
            let (plain, markup) = plain_text_of(raw, ext);
            suggest(&normalize_text(&plain), markup).map(|o| o.map(|(id, _)| id))
        };
        // RTF EULA with `cc0` in picture hex, the font table and an ignorable destination.
        let rtf = rtf_eula();
        assert!(rtf.contains("cc0"));
        assert_eq!(s(&rtf, "rtf"), Ok(None));
        let words = normalize_text(&plain_text(&rtf, "rtf"));
        assert!(words.contains("end user licence agreement"), "{words}");
        assert!(words.contains("copyright © 2026"), "{words}");
        assert!(!words.contains("cc0"), "{words}");
        // Hex runs are dropped from any text (picture data outside a recognised RTF group).
        let blob: String = (0..64u32).map(|k| format!("{k:04x}cc0\n")).collect();
        assert!(blob.lines().any(|l| l.ends_with("cc0")));
        assert_eq!(
            s(&format!("Licence data:\ncc0\n{blob}cc0\nend"), "txt"),
            Ok(None)
        );
        // HTML with colours in CSS and in a style attribute.
        let html = "<!DOCTYPE html><html><head><style>h1{color:#fcc0cb} .x{background:#ccc0}\
                    </style><script>var c='cc0';</script></head><body style=\"color:#acc000\">\
                    <h1>Licence</h1><p>Commercial licence. All rights reserved.</p>\
                    <!-- cc0 template --><p class=\"cc0\">Do not share.</p></body></html>";
        assert_eq!(s(html, "html"), Ok(None));
        // A bare substring in plain text is not a word either.
        assert_eq!(
            s("Colour palette: #fcc0cb, #ccc0aa, 0x1cc0.", "txt"),
            Ok(None)
        );
        assert_eq!(s("Asset id acc0unt-cc0x.", "txt"), Ok(None));
        // Genuine CC0 texts still match: plain, RTF and HTML.
        assert_eq!(s("CC0 1.0 Universal", "txt"), Ok(Some("CC0-1.0")));
        assert_eq!(s("Released under CC0-1.0.", "md"), Ok(Some("CC0-1.0")));
        assert_eq!(
            s("License: (Creative Commons Zero, CC0)", "txt"),
            Ok(Some("CC0-1.0"))
        );
        assert_eq!(
            s("All assets are public domain (CC0).", "md"),
            Ok(Some("CC0-1.0"))
        );
        // RTF and HTML need the publicdomain/zero URL, "creative commons zero" or "public
        // domain" beside a bare cc0 (contract v5 §19.25.9 item 4).
        assert_eq!(
            s(
                "{\\rtf1\\ansi{\\fonttbl{\\f0 Arial;}}\\pard License: CC0 1.0 Universal\\par}",
                "rtf"
            ),
            Ok(None)
        );
        assert_eq!(
            s(
                "{\\rtf1\\ansi{\\fonttbl{\\f0 Arial;}}\\pard License: CC0 1.0 Universal, \
                 public domain\\par}",
                "rtf"
            ),
            Ok(Some("CC0-1.0"))
        );
        assert_eq!(
            s(
                "<html><body><p>Licence: <a href=\"https://creativecommons.org/publicdomain/zero/1.0/\">\
                 public domain</a></p></body></html>",
                "html"
            ),
            Ok(Some("CC0-1.0"))
        );
        assert_eq!(
            s(
                "<html><body><style>p{color:#fcc0cb}</style><p>CC0 1.0 Universal</p></body></html>",
                "htm"
            ),
            Ok(None)
        );
        assert_eq!(
            s(
                "<html><body><style>p{color:#fcc0cb}</style><p>CC0 1.0 Universal \
                 (Creative Commons Zero)</p></body></html>",
                "htm"
            ),
            Ok(Some("CC0-1.0"))
        );
        // A CC-BY link in an href still turns the CC0 rule off.
        assert_eq!(
            s(
                "<html><p>cc0 <a href='https://creativecommons.org/licenses/by/4.0/'>x</a></p></html>",
                "html"
            ),
            Ok(Some("CC-BY-4.0"))
        );
        // Markdown keeps its autolinks (tags are stripped only from HTML documents).
        assert_eq!(
            s(
                "Licence: <https://creativecommons.org/publicdomain/zero/1.0/>",
                "md"
            ),
            Ok(Some("CC0-1.0"))
        );
        assert!(mentions_licence("public domain (cc0)"));
        assert!(!mentions_licence("#fcc0cb"));
    }

    /// Contract v5 §19.25.9 item 4: when a bare `cc0` is not evidence.
    #[test]
    fn cc0_guard() {
        let s = |t: &str, markup: bool| {
            suggest(&normalize_text(t), markup).map(|o| o.map(|(id, _)| id))
        };
        // Negated within 3 words, in its sentence.
        for t in [
            "This pack is NOT CC0.",
            "this pack is not cc0. this end user license agreement is a commercial licence",
            "It isn't CC0.",
            "It isn\u{2019}t CC0.",
            "is not a cc0 licence",
            "a non-cc0 licence",
            "no cc0",
            "not under a cc0 licence",
        ] {
            assert_eq!(s(t, false), Ok(None), "{t}");
        }
        for t in [
            // More than 3 words after the negation.
            "Not for resale; the art itself is CC0.",
            "Not included in this bundle are the CC0 sound effects",
            // In another sentence.
            "No attribution required. CC0 1.0 Universal.",
            "Do not ask. CC0!",
            // A later cc0 that counts.
            "This is not CC0 1.0? Yes, it is: CC0 1.0.",
        ] {
            assert_eq!(s(t, false), Ok(Some("CC0-1.0")), "{t}");
        }
        // The strong forms are never negated by this rule.
        assert_eq!(
            s("Not a lawyer. creative commons zero applies", false),
            Ok(Some("CC0-1.0"))
        );
        // Inside a foreign URL: not evidence; the CC0 deed URL and link text are.
        for t in [
            "https://example.invalid/shop/cc0-alternatives store",
            "see (https://example.invalid/cc0) for more",
            "www.example.invalid/cc0/faq",
            "<https://example.invalid/a?licence=cc0>",
        ] {
            assert_eq!(s(t, false), Ok(None), "{t}");
        }
        for t in [
            "[CC0](https://example.invalid/x)",
            "cc0 (https://example.invalid/x)",
            "https://creativecommons.org/publicdomain/zero/1.0/",
        ] {
            assert_eq!(s(t, false), Ok(Some("CC0-1.0")), "{t}");
        }
        // Markup needs the URL, "creative commons zero" or "public domain".
        assert_eq!(s("cc0 1.0 universal", true), Ok(None));
        assert_eq!(s("cc0 1.0 universal", false), Ok(Some("CC0-1.0")));
        for t in [
            "cc0 1.0 universal, public domain",
            "cc0 https://creativecommons.org/publicdomain/zero/1.0/",
            "creative commons zero (cc0)",
        ] {
            assert_eq!(s(t, true), Ok(Some("CC0-1.0")), "{t}");
        }
        // The evidence points at the match that counted.
        let text = normalize_text("This is not CC0. Some art: CC0 1.0 Universal.");
        let Ok(Some((_, ev))) = suggest(&text, false) else {
            panic!("{text}")
        };
        assert!(ev.contains("art: cc0 1.0"), "{ev}");
        assert_eq!(cc0_at(&text, false), text.rfind("cc0"));
    }

    #[test]
    fn markup_strippers_are_total() {
        // Unterminated constructs end the text, never panic or loop.
        for raw in [
            "{\\rtf1 {\\pict abc",
            "{\\rtf1 \\'",
            "{\\rtf1 \\'z",
            "{\\rtf1 \\bin99999999 x",
            "{\\rtf1 \\",
            "{\\rtf1 }}}}} text",
        ] {
            let _ = plain_text(raw, "rtf");
        }
        for raw in [
            "<html><p",
            "<html><!-- x",
            "<html><script>x",
            "<html>&",
            "<html>é<b>ü</b>&amp;",
        ] {
            let _ = plain_text(raw, "html");
        }
        assert_eq!(
            normalize_text(&plain_text("<html>é<b>ü</b>&amp;</html>", "html")),
            "é ü &"
        );
    }

    /// FE-7 L10: bidi overrides and isolates never reach the evidence.
    #[test]
    fn evidence_has_no_bidi_controls() {
        let text = normalize_text("Licence \u{202E}0CC\u{202C} \u{2066}CC0 1.0\u{2069} \u{200B}ok");
        let at = find_word(&text, "cc0").unwrap();
        let e = evidence(&text, at);
        assert!(e.contains("cc0 1.0"), "{e}");
        assert!(
            !e.chars().any(
                |c| matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200B}')
            ),
            "{e:?}"
        );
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
