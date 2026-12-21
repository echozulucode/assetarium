//! Licence file detection near a pack root (contract v5 §19.24.3). Owner: WP-71C (core-engineer).
//!
//! Read-only: the pack root and the folders up to three levels below it (§19.27.3), regular files
//! only, no links, at most 32 distinct licence texts. File text is untrusted data: it is matched
//! against fixed rules and never followed.

use std::fs;
use std::io::Read;
use std::path::Path;

use crate::dto::{LicenseCandidate, LicenseDetection};

/// Distinct candidates listed at most (§19.24.3; identical texts count once, §19.27.3).
pub const MAX_CANDIDATES: usize = 32;
/// Folder levels below the pack root whose files are looked at (§19.27.3).
pub const MAX_DEPTH: usize = 3;
/// Folders listed at most in one detection; past it the result says `complete: false`.
pub const MAX_FOLDERS: usize = 4096;
/// Candidate files whose text is read at most (identical copies included).
pub const MAX_TEXT_READS: usize = 512;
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
    let (plain, markup) = plain_text_of(&decode_text(&bytes), ext);
    Some(Text {
        words: normalize_text(&plain),
        markup,
    })
}

/// UTF-16 with a byte-order mark (LE or BE) is decoded (§19.27.3); anything else is read as UTF-8,
/// lossily.
fn decode_text(bytes: &[u8]) -> String {
    let utf16 = |be: bool| {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| {
                if be {
                    u16::from_be_bytes([c[0], c[1]])
                } else {
                    u16::from_le_bytes([c[0], c[1]])
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, ..] => utf16(false),
        [0xFE, 0xFF, ..] => utf16(true),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

// ------------------------------------------------------------------------------- recording

/// What [`record_detected`] did for one pack (§19.27.3).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct DetectOutcome {
    pub pack: String,
    /// `recorded` | `would-record` (dry run) | `kept` | `own` | `ambiguous` | `unidentified` |
    /// `none` | `no-folder` | `error`
    pub status: String,
    /// The licence recorded, kept or found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl DetectOutcome {
    fn new(pack: &str, status: &str) -> Self {
        Self {
            pack: pack.to_owned(),
            status: status.to_owned(),
            license: None,
            file: None,
            reason: None,
        }
    }
}

/// Detect the licence of one pack and record it when the pack has none, is not the developer's
/// own, its folder is here and the suggestion is unambiguous (§19.27.3). `apply: false` reports
/// what would happen. Never replaces a licence.
pub fn record_detected(
    cfg: &crate::config::Config,
    pack: &asset_core::types::PackId,
    apply: bool,
    clock: &dyn asset_core::clock::Clock,
) -> DetectOutcome {
    record_detected_synced(cfg, pack, apply, clock, true)
}

/// [`record_detected`]; `sync: false` leaves the index sync to the caller ([`detect_all`]).
fn record_detected_synced(
    cfg: &crate::config::Config,
    pack: &asset_core::types::PackId,
    apply: bool,
    clock: &dyn asset_core::clock::Clock,
    sync: bool,
) -> DetectOutcome {
    use asset_core::pack::PackYaml;
    let mut out = DetectOutcome::new(pack.as_str(), "error");
    let catalog = match cfg.catalog() {
        Ok(c) => c.to_path_buf(),
        Err(e) => {
            out.reason = Some(e.to_string());
            return out;
        }
    };
    let py = match PackYaml::load(&PackYaml::path_in(&catalog, pack)) {
        Ok(p) => p,
        Err(e) => {
            out.reason = Some(e.to_string());
            return out;
        }
    };
    let roots = asset_core::paths::Roots::load(&cfg.roots)
        .unwrap_or_else(|_| asset_core::paths::Roots::from_map([]));
    let root = roots
        .root(pack)
        .ok()
        .filter(|r| r.is_dir())
        .map(Path::to_path_buf);
    let detection = root.as_deref().map(detect);
    if let Some(l) = &py.license {
        out.status = "kept".to_owned();
        out.license = Some(l.id.clone());
        out.file = l.file.clone();
        if let Some(sug) = detection.as_ref().and_then(|d| d.suggested.as_deref()) {
            if sug != l.id {
                out.reason = Some(format!("the pack's licence file suggests {sug}"));
            }
        }
        return out;
    }
    if py.own {
        out.status = "own".to_owned();
        return out;
    }
    let Some(d) = detection else {
        out.status = "no-folder".to_owned();
        out.reason = Some("the pack's folder is not available on this machine".to_owned());
        return out;
    };
    if d.ambiguous {
        out.status = "ambiguous".to_owned();
        out.reason = Some(format!(
            "licence files disagree: {}",
            d.candidates
                .iter()
                .filter_map(|c| c.suggested.as_ref().map(|s| format!("{} ({s})", c.path)))
                .collect::<Vec<_>>()
                .join(", ")
        ));
        return out;
    }
    let (Some(id), Some(file)) = (d.suggested.clone(), d.suggested_file.clone()) else {
        out.status = if d.candidates.is_empty() {
            "none"
        } else {
            "unidentified"
        }
        .to_owned();
        if let Some(c) = d.candidates.first() {
            out.file = Some(c.path.clone());
        }
        return out;
    };
    out.license = Some(id.clone());
    out.file = Some(file.clone());
    if !apply {
        out.status = "would-record".to_owned();
        return out;
    }
    let req = crate::dto::SetLicenseRequest {
        pack: pack.to_string(),
        license: Some(crate::dto::LicenseSpec {
            id,
            file: Some(file),
            commit_to_repo: None,
        }),
    };
    let date: String = clock.now_utc().chars().take(10).collect();
    match crate::ingest::set_license_synced(cfg, &req, Some(date), sync) {
        Ok(_) => out.status = "recorded".to_owned(),
        Err(e) => out.reason = Some(e.to_string()),
    }
    out
}

/// [`record_detected`] for every active pack (or only those with no licence and not own when
/// `missing_only`), in pack order (§19.27.3).
pub fn detect_all(
    cfg: &crate::config::Config,
    apply: bool,
    missing_only: bool,
    clock: &dyn asset_core::clock::Clock,
) -> Result<Vec<DetectOutcome>, crate::CatalogError> {
    use asset_core::pack::PackYaml;
    let catalog = cfg.catalog()?.to_path_buf();
    let slugs =
        asset_core::index::build::list_pack_slugs(&catalog).map_err(crate::reader::map_data)?;
    let mut out = Vec::new();
    for slug in slugs {
        let Ok(pack) = slug.parse::<asset_core::types::PackId>() else {
            continue;
        };
        if missing_only {
            match PackYaml::load(&PackYaml::path_in(&catalog, &pack)) {
                Ok(p) if p.license.is_some() || p.own => continue,
                _ => {}
            }
        }
        out.push(record_detected_synced(cfg, &pack, apply, clock, false));
    }
    // One index sync for the whole batch, not one per recorded pack: a first check of a large
    // catalog records many packs, and a sync per pack kept the index busy (Eric, 2026-12-21).
    if out.iter().any(|o| o.status == "recorded") {
        let roots = asset_core::paths::Roots::load(&cfg.roots)
            .unwrap_or_else(|_| asset_core::paths::Roots::from_map([]));
        if let Err(e) = crate::reader::sync_index(&catalog, cfg, roots) {
            tracing::warn!("the index sync after recording licences failed: {e}");
        }
    }
    Ok(out)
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

/// Words that negate a `cc0` or `creative commons zero` up to 6 words after them (contract v5
/// §19.26.10); `is not` and `does not` are covered by `not`. Apostrophes are straight here: a
/// curly one is read as straight.
const NEGATIONS: &[&str] = &[
    "not", "no", "non", "never", "isn't", "doesn't", "don't", "aren't", "wasn't", "weren't",
];

/// How many words before a match a [`NEGATIONS`] word negates it (§19.26.10).
const NEGATION_WINDOW: usize = 6;

/// The `creativecommons.org` CC0 deed path, which a URL around a match may contain (§19.26.10).
const ZERO_DEED: &str = "creativecommons.org/publicdomain/zero/";

/// Where each sentence of `text` starts (§19.26.10), ascending: after every `.`, `!`, `?` or `;`
/// that is followed by whitespace or the end of the text. A line break is whitespace, so
/// `No credit required.\nCC0` puts the `cc0` in a sentence of its own. One pass (FE-8 M4).
fn sentence_starts(text: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut it = text.char_indices().peekable();
    while let Some((k, c)) = it.next() {
        if matches!(c, '.' | '!' | '?' | ';') && it.peek().is_none_or(|(_, n)| n.is_whitespace()) {
            out.push(k + 1);
        }
    }
    out
}

/// The CC0 evidence scan of one text (FE-8 M4: linear in the text). Sentence starts are computed
/// once; a match looks back over at most [`NEGATION_WINDOW`] words, and the URLs of a token are
/// worked out once for all the matches in it (matches are asked in increasing order).
struct Cc0Scan<'t> {
    text: &'t str,
    starts: Vec<usize>,
    /// The last token examined: `(start, end, where its first foreign URL starts)`.
    token: std::cell::Cell<Option<(usize, usize, Option<usize>)>>,
}

impl<'t> Cc0Scan<'t> {
    fn new(text: &'t str) -> Cc0Scan<'t> {
        Cc0Scan {
            text,
            starts: sentence_starts(text),
            token: std::cell::Cell::new(None),
        }
    }

    /// Where the sentence of the match at `at` starts.
    fn sentence_start(&self, at: usize) -> usize {
        match self.starts.partition_point(|&s| s <= at) {
            0 => 0,
            k => self.starts[k - 1],
        }
    }

    /// The match at `at` is negated: one of the [`NEGATION_WINDOW`] words before it, within its
    /// sentence, is a [`NEGATIONS`] word (`this pack is not licensed under the cc0 licence`,
    /// `non-cc0`, `never cc0`). Not when that word opens `… required` or `… rights reserved`
    /// (`attribution not required (cc0)`, `no rights reserved: cc0 1.0 universal`; FE-8 L8).
    fn negated(&self, at: usize) -> bool {
        let start = self.sentence_start(at);
        let word_char = |c: char| c.is_alphanumeric() || c == '\'' || c == '\u{2019}';
        // The last words before `at`, read backwards and then put in order.
        let mut words: Vec<&str> = Vec::with_capacity(NEGATION_WINDOW);
        let mut end: Option<usize> = None;
        for (k, c) in self.text[start..at].char_indices().rev() {
            if word_char(c) {
                if end.is_none() {
                    end = Some(k + c.len_utf8());
                }
            } else if let Some(e) = end.take() {
                words.push(&self.text[start + k + c.len_utf8()..start + e]);
                if words.len() == NEGATION_WINDOW {
                    break;
                }
            }
        }
        if let Some(e) = end {
            if words.len() < NEGATION_WINDOW {
                words.push(&self.text[start..start + e]);
            }
        }
        words.reverse();
        (0..words.len()).any(|i| {
            let w = words[i].replace('\u{2019}', "'");
            if !NEGATIONS.contains(&w.as_str()) {
                return false;
            }
            let next = |j: usize| words.get(i + j).copied();
            let exempt = next(1) == Some("required")
                || (next(1) == Some("rights") && next(2) == Some("reserved"));
            !exempt
        })
    }

    /// The match at `at` sits inside a URL that is not a `creativecommons.org/publicdomain/zero/`
    /// one (§19.26.10): a link target such as `https://example.invalid/shop/cc0-alternatives` or
    /// `example.invalid/cc0-free` says nothing of the licence. The token around the match runs up
    /// to whitespace or `" ' ( ) [ ] < >`; a URL in it is `scheme://…`, `www.…` or a scheme-less
    /// `host.tld/…`, and runs to the end of the token. The text of a Markdown link (`[CC0](…)`)
    /// is not inside the URL.
    fn in_foreign_url(&self, at: usize) -> bool {
        let text = self.text;
        let (start, end, foreign) = match self.token.get() {
            Some(t @ (s, e, _)) if s <= at && at < e => t,
            _ => {
                let stop = |c: char| {
                    c.is_whitespace() || matches!(c, '"' | '\'' | '(' | ')' | '[' | ']' | '<' | '>')
                };
                let start = text[..at]
                    .char_indices()
                    .rev()
                    .find(|&(_, c)| stop(c))
                    .map_or(0, |(k, c)| k + c.len_utf8());
                let end = text[at..].find(stop).map_or(text.len(), |k| at + k);
                let t = (start, end, first_foreign_url(&text[start..end]));
                self.token.set(Some(t));
                t
            }
        };
        debug_assert!(start <= at && at <= end);
        foreign.is_some_and(|u0| u0 <= at - start)
    }
}

/// Where the first URL of `token` starts that does not contain the CC0 deed path after its start
/// (§19.26.10), relative to the token. A URL starts at the scheme before a `://`, at a `www.`, or
/// at the host of a scheme-less `host.tld/`.
fn first_foreign_url(token: &str) -> Option<usize> {
    let scheme = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.');
    let schemes = token.match_indices("://").map(|(k, _)| {
        token[..k]
            .char_indices()
            .rev()
            .take_while(|(_, c)| scheme(*c))
            .last()
            .map_or(k, |(j, _)| j)
    });
    let wwws = token.match_indices("www.").map(|(k, _)| k);
    let hosts = token
        .match_indices('/')
        .filter_map(|(k, _)| host_before(token, k));
    // `token[u0..]` contains the deed path exactly when its last occurrence starts at or after u0.
    let deed = token.rfind(ZERO_DEED);
    schemes
        .chain(wwws)
        .chain(hosts)
        .filter(|&u0| deed.is_none_or(|d| d < u0))
        .min()
}

/// A scheme-less host directly before byte `slash` of `token` (which is a `/`): labels
/// `[a-z0-9-]+` joined by `.`, at least two, the last (the TLD) `[a-z]{2,24}` (§19.26.10). Returns
/// where the host starts.
fn host_before(token: &str, slash: usize) -> Option<usize> {
    let host_char = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.';
    let run_len: usize = token[..slash]
        .chars()
        .rev()
        .take_while(|c| host_char(*c))
        .map(char::len_utf8)
        .sum();
    let mut labels = token[slash - run_len..slash].rsplit('.');
    let tld = labels.next()?;
    if !(2..=24).contains(&tld.len()) || !tld.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    let (mut start, mut n) = (slash - tld.len(), 1);
    for label in labels.take_while(|l| !l.is_empty()) {
        start -= label.len() + 1;
        n += 1;
    }
    (n >= 2).then_some(start)
}

/// Phrases of a commercial or proprietary licence (FE-8 M3): a file with one of them suggests CC0
/// only when it also has the CC0 deed URL or the CC0 legal code itself, so an EULA that mentions
/// CC0 favourably (`Unlike our free CC0 packs, this pack is sold under a commercial licence. All
/// rights reserved.`) pre-fills nothing. Matched at the start of a word (`commercial licen` covers
/// licence, license, licences and licensed).
const COMMERCIAL: &[&str] = &[
    "all rights reserved",
    "commercial licen",
    "proprietary",
    "may not be redistributed",
];

/// `word` occurs in `text` where the character before it is not a letter or digit.
fn starts_word(text: &str, word: &str) -> bool {
    let mut from = 0;
    while let Some(k) = text.get(from..).and_then(|t| t.find(word)) {
        let at = from + k;
        if !text[..at]
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric)
        {
            return true;
        }
        from = at + word.chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// The text has a [`COMMERCIAL`] phrase and neither the CC0 deed URL nor the CC0 legal code
/// (`CC0 1.0 Universal` with its `Statement of Purpose` and the `Affirmer`): no CC0 suggestion.
fn commercial_without_cc0_deed(text: &str) -> bool {
    COMMERCIAL.iter().any(|w| starts_word(text, w))
        && !text.contains("publicdomain/zero/")
        && !(find_word(text, "cc0 1.0 universal").is_some()
            && find_word(text, "statement of purpose").is_some()
            && find_word(text, "affirmer").is_some())
}

/// Where the text is CC0 evidence (contract v5 §19.24.3 with the guard v2 of §19.26.10): the first
/// `publicdomain/zero/1.0` (never negated), or the first `creative commons zero` or bare `cc0`
/// that counts. Those two do not count when negated ([`Cc0Scan::negated`]) or inside a foreign URL
/// ([`Cc0Scan::in_foreign_url`]); in an RTF or HTML file (`markup`) a bare `cc0` counts only when
/// the file also has the `publicdomain/zero/` URL, `creative commons zero` or `public domain`
/// (unchanged). Linear in the text (FE-8 M4).
fn cc0_at(text: &str, markup: bool) -> Option<usize> {
    let strong = find_word(text, "publicdomain/zero/1.0");
    let scan = Cc0Scan::new(text);
    let counts = |at: usize| !scan.in_foreign_url(at) && !scan.negated(at);
    let phrase = word_positions(text, "creative commons zero").find(|&at| counts(at));
    let markup_ok = !markup
        || strong.is_some()
        || text.contains("publicdomain/zero/")
        || find_word(text, "creative commons zero").is_some()
        || find_word(text, "public domain").is_some();
    let bare = markup_ok
        .then(|| word_positions(text, "cc0").find(|&at| counts(at)))
        .flatten();
    [strong, phrase, bare].into_iter().flatten().min()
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
    let cc0 = if commercial_without_cc0_deed(text) {
        None
    } else {
        cc0_at(text, markup)
    };
    if let Some(at) = cc0 {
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

/// Candidate-named files (regular, not links) and folders (not links) directly in `dir`, each
/// sorted by name, and whether the listing was read to its end.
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
        // `file_type` does not follow links: a link (to a file or a folder) is never followed.
        let Ok(ft) = e.file_type() else {
            continue;
        };
        if ft.is_dir() {
            dirs.push(name);
        } else if ft.is_file() && name_kind(&name).is_some() {
            // Only candidate names are stat'ed: deep folders of a large pack stay cheap.
            if let Ok(md) = fs::symlink_metadata(e.path()) {
                if md.is_file() {
                    files.push((name, md.len()));
                }
            }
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

/// Licence files under `root` (up to [`MAX_DEPTH`] folders down, §19.27.3) and the SPDX id their
/// text suggests, if unambiguous (§19.24.3). Identical texts are one candidate.
pub fn detect(root: &Path) -> LicenseDetection {
    // Breadth first (§19.27.3): the root's files, then the files of every first-level folder in
    // name order, then the second level, down to MAX_DEPTH folders below the root.
    let mut places: Vec<(String, String, u64)> = Vec::new();
    let mut complete = true;
    let mut level: Vec<String> = vec![String::new()];
    let mut folders = 0usize;
    for depth in 0..=MAX_DEPTH {
        let mut next = Vec::new();
        for rel in &level {
            if folders >= MAX_FOLDERS {
                complete = false;
                break;
            }
            folders += 1;
            let dir = rel
                .split('/')
                .filter(|s| !s.is_empty())
                .fold(root.to_path_buf(), |p, s| p.join(s));
            let (files, dirs, ok) = list_dir(&dir);
            complete &= ok;
            let join = |n: &str| {
                if rel.is_empty() {
                    n.to_owned()
                } else {
                    format!("{rel}/{n}")
                }
            };
            places.extend(files.into_iter().map(|(n, b)| (join(&n), n, b)));
            if depth < MAX_DEPTH {
                next.extend(dirs.iter().map(|d| join(d)));
            }
        }
        if next.is_empty() || folders >= MAX_FOLDERS {
            if !next.is_empty() {
                complete = false;
            }
            break;
        }
        level = next;
    }

    let mut candidates: Vec<LicenseCandidate> = Vec::new();
    // Normalized text hash -> index in `candidates` (identical texts are one candidate).
    let mut seen: std::collections::HashMap<blake3::Hash, usize> = std::collections::HashMap::new();
    let mut double = false;
    let mut reads = 0usize;
    for (rel, name, bytes) in places {
        let Some(kind) = name_kind(&name) else {
            continue;
        };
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
            duplicates: 0,
        };
        if kind == NameKind::Pdf {
            if candidates.len() >= MAX_CANDIDATES {
                complete = false;
                break;
            }
            candidates.push(c);
            continue;
        }
        if reads >= MAX_TEXT_READS {
            complete = false;
            break;
        }
        reads += 1;
        let Some(text) = read_text(&path, ext_of(&name.to_lowercase())) else {
            // Unreadable: a licence file by name is still listed, a read-me is not.
            if kind == NameKind::License {
                if candidates.len() >= MAX_CANDIDATES {
                    complete = false;
                    break;
                }
                candidates.push(c);
            }
            continue;
        };
        if kind == NameKind::Readme && !mentions_licence(&text.words) {
            continue;
        }
        let key = blake3::hash(text.words.as_bytes());
        if let Some(&i) = seen.get(&key) {
            candidates[i].duplicates += 1;
            continue;
        }
        if candidates.len() >= MAX_CANDIDATES {
            complete = false;
            break;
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
        seen.insert(key, candidates.len());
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
            duplicates: 0,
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
        // Negated within 6 words (§19.26.10; v1 had 3), in its sentence.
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
            // More than 6 words after the negation (7), or another sentence.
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

    /// Contract v5 §19.26.10 (WP-76C1): the CC0 guard v2 must / must-not tables, end to end
    /// through [`detect`] with the QA-9 N3 probe files (`docs/evidence/phase6/qa-9/scripts/
    /// gen_lic.py`; the legal code abbreviated), plus the frozen positives and the documented
    /// false negative.
    #[test]
    fn cc0_guard_v2() {
        const LEGAL: &str = "Creative Commons Legal Code\n\nCC0 1.0 Universal\n\n    \
            CREATIVE COMMONS CORPORATION IS NOT A LAW FIRM AND DOES NOT PROVIDE\n    LEGAL \
            SERVICES. DISTRIBUTION OF THIS DOCUMENT DOES NOT CREATE AN\n    ATTORNEY-CLIENT \
            RELATIONSHIP. CREATIVE COMMONS PROVIDES THIS\n    INFORMATION ON AN \"AS-IS\" BASIS. \
            CREATIVE COMMONS MAKES NO WARRANTIES\n\nStatement of Purpose\n\nFor these and/or \
            other purposes and motivations, and without any\nexpectation of additional \
            consideration or compensation, the person\nassociating CC0 with a Work (the \
            \"Affirmer\"), to the extent that he or she\nis an owner of Copyright and Related \
            Rights in the Work, voluntarily\nelects to apply CC0 to the Work and publicly \
            distribute the Work under its\nterms.\n";
        const KENNEY: &str = "\n\n\tBlocky Characters (1.0)\n\n\tCreated/distributed by Kenney \
            (www.kenney.nl)\n\tCreation date: 01-02-2020\n\n\t\t\t------------------------------\n\n\
            \tLicense: (Creative Commons Zero, CC0)\n\thttp://creativecommons.org/publicdomain/\
            zero/1.0/\n\n\tThis content is free to use in personal, educational and commercial \
            projects.\n\tSupport us by crediting Kenney or www.kenney.nl (this is not mandatory)\n\n\
            \t\t\t------------------------------\n\n\tDonate:   http://support.kenney.nl\n\t\
            Patreon:  http://patreon.com/kenney/\n";
        let cc0 = Some("CC0-1.0");
        let probes: &[(&str, &str, &str, Option<&str>)] = &[
            // QA-9 N3 positives.
            ("pos-kenney", "License.txt", KENNEY, cc0),
            ("pos-legalcode", "LICENSE", LEGAL, cc0),
            ("pos-html-pdzero", "License.html", "<!DOCTYPE html><html><body><p>Licence: <a href=\"https://creativecommons.org/publicdomain/zero/1.0/\">CC0 1.0 Universal</a></p></body></html>", cc0),
            ("pos-html-pdzero-text", "License.html", "<html><body><p>These assets are CC0.</p><p>See https://creativecommons.org/publicdomain/zero/1.0/ for details.</p></body></html>", cc0),
            ("pos-readme", "README.md", "# Pack\nAll assets are released under CC0 1.0 (public domain).\n", cc0),
            ("pos-no-attrib-then-cc0", "License.txt", "No attribution required. CC0 1.0\n", cc0),
            ("rtf-pdzero", "EULA.rtf", r"{\rtf1\ansi{\fonttbl\f0 Arial;}\pard These assets are CC0. https://creativecommons.org/publicdomain/zero/1.0/\par}", cc0),
            // Frozen positives of v2.
            ("obs-period-newline", "License.txt", "No credit required.\nCC0\n", cc0),
            ("seven-words", "License.txt", "Not included in this bundle are the CC0 sound effects\n", cc0),
            // QA-9 N3 observations that v2 turns into negatives.
            ("obs-4words", "License.txt", "This pack is not licensed under the CC0 licence.\n", None),
            ("obs-doesnt", "License.txt", "This pack doesn't use CC0; commercial licence.\n", None),
            ("obs-never", "License.txt", "These assets were never CC0. Commercial licence.\n", None),
            ("obs-not-ccz", "License.txt", "This pack is not Creative Commons Zero. Commercial licence.\n", None),
            ("obs-bare-domain", "License.txt", "Commercial licence. Terms: example.invalid/cc0-free\n", None),
            // QA-9 N3 negatives (QA-8 and the v1 boundary probes) stay negative.
            ("qa8-negation", "License.txt", "This pack is not CC0. This End User License Agreement is a commercial licence from Example Studio.\n", None),
            ("qa8-html-href", "License.html", "<!DOCTYPE html><html><body><h1>End User Licence</h1><p>All rights reserved by Example Studio. <a href=\"https://example.invalid/shop/cc0-alternatives\">store</a></p></body></html>", None),
            ("neg-isnt", "License.txt", "This asset pack isn't CC0; it is licensed for use in one game only.\n", None),
            ("neg-isnt-curly", "License.txt", "This asset pack isn\u{2019}t CC0, it is a commercial licence.\n", None),
            ("neg-is-not-upper", "License.txt", "THIS PACK IS NOT CC0.\n", None),
            ("neg-non-hyphen", "License.txt", "A non-CC0 commercial licence.\n", None),
            ("neg-no", "License.txt", "No CC0 here: commercial licence.\n", None),
            ("neg-3words", "License.txt", "This pack is not under a CC0 licence.\n", None),
            ("neg-newline", "License.txt", "This pack is not\nCC0 licensed.\n", None),
            ("url-txt-foreign", "License.txt", "Commercial licence. More at https://example.invalid/cc0-free/terms\n", None),
            ("url-www-foreign", "License.txt", "Commercial licence. More at www.example.invalid/cc0/terms\n", None),
            ("html-bare-cc0", "License.html", "<html><body><p>CC0</p></body></html>", None),
            ("rtf-bare-cc0", "EULA.rtf", r"{\rtf1\ansi{\fonttbl\f0 Arial;}\pard CC0 assets\par}", None),
            // Accepted false negative (§19.26.10): one sentence, `no` 4 words before.
            ("accepted-false-negative", "License.txt", "Free to use, no attribution required, CC0 1.0\n", None),
        ];
        let dir = tempfile::tempdir().unwrap();
        let mut failed = Vec::new();
        for (name, file, text, want) in probes {
            let root = dir.path().join(name);
            fs::create_dir_all(&root).unwrap();
            fs::write(root.join(file), text).unwrap();
            let d = detect(&root);
            if d.suggested.as_deref() != *want || d.ambiguous {
                failed.push(format!("{name}: want {want:?}, got {:?}", d.suggested));
            }
        }
        assert!(failed.is_empty(), "{failed:#?}");
        assert_eq!(probes.len(), 28);

        // Rule details on normalized text.
        let s = |t: &str| suggest(&normalize_text(t), false).map(|o| o.map(|(id, _)| id));
        for w in [
            "not",
            "no",
            "non",
            "never",
            "isn't",
            "doesn't",
            "don't",
            "aren't",
            "wasn't",
            "weren't",
            "isn\u{2019}t",
            "doesn\u{2019}t",
        ] {
            assert_eq!(
                s(&format!("{w} one two three four five CC0")),
                Ok(None),
                "{w}"
            );
            assert_eq!(
                s(&format!("{w} one two three four five six CC0")),
                Ok(cc0),
                "{w}"
            );
        }
        for t in [
            // A sentence ends at . ! ? ; followed by whitespace.
            "Not that. CC0",
            "Not that! CC0",
            "Not that? CC0",
            "Not that; CC0",
            "Not that.\tCC0",
            // `does not` and `is not` through `not`; no terminator without whitespace after it.
            "Never mind.CC0 is fine.",
        ] {
            let want = if t.starts_with("Never mind.") {
                Ok(None)
            } else {
                Ok(cc0)
            };
            assert_eq!(s(t), want, "{t}");
        }
        // The phrase is negated and URL-guarded like a bare cc0; the deed URL never is.
        assert_eq!(s("It does not use creative commons zero."), Ok(None));
        assert_eq!(s("Not that. Creative Commons Zero."), Ok(cc0));
        assert_eq!(
            s("Not CC0: https://creativecommons.org/publicdomain/zero/1.0/"),
            Ok(cc0)
        );
        // Scheme-less URLs: host labels joined by dots, a 2-24 letter TLD, then `/`.
        for t in [
            "terms: example.invalid/cc0-free",
            "see shop.example.co/x/cc0",
            "(sub-1.example.museum/cc0)",
            "terms:example.invalid/cc0",
        ] {
            assert_eq!(s(t), Ok(None), "{t}");
        }
        for t in [
            "v1.0/cc0",              // TLD with a digit
            "example.x/cc0",         // TLD of one letter
            "cc0/public-domain",     // no host
            "example.invalid /cc0",  // not directly followed by `/`
            "example.invalid/x cc0", // another token
            "creativecommons.org/publicdomain/zero/cc0",
        ] {
            assert_eq!(s(t), Ok(cc0), "{t}");
        }
    }

    /// FE-8 M3, L8: commercial texts that mention CC0 favourably suggest nothing unless they carry
    /// the deed URL or the CC0 legal code; `no rights reserved` and `not required` do not negate.
    #[test]
    fn fe8_commercial_guard() {
        let cc0 = Some("CC0-1.0");
        let s = |t: &str| suggest(&normalize_text(t), false).map(|o| o.map(|(id, _)| id));
        for t in [
            // The four texts FE-8 M3 measured.
            "END USER LICENSE AGREEMENT\nUnlike our free CC0 packs, this pack is sold under a commercial licence. All rights reserved. Redistribution is prohibited.",
            "END USER LICENSE AGREEMENT\nOur other packs are CC0. This pack is licensed for use in a single game only. All rights reserved.",
            "END USER LICENSE AGREEMENT\nLooking for CC0 assets? Visit our website. This licence is non-transferable and redistribution is prohibited. All rights reserved.",
            "END USER LICENSE AGREEMENT\nThese assets are provided without a CC0 dedication; all rights reserved.",
            // Each phrase on its own.
            "Unlike our CC0 freebies, this is a commercial license.",
            "Commercial licensing only. Our CC0 packs are elsewhere.",
            "Proprietary assets. See our CC0 collection for free ones.",
            "CC0 packs are on our site. These files may not be redistributed.",
            "(c) Example Studio, all rights reserved. Not CC0... yet our CC0 page has more.",
        ] {
            assert_eq!(s(t), Ok(None), "{t}");
        }
        // The deed URL or the legal code keeps the suggestion.
        for t in [
            "All rights reserved for the logo. The art is CC0: https://creativecommons.org/publicdomain/zero/1.0/",
            "Commercial licence for the code; textures under CC0 (creativecommons.org/publicdomain/zero/1.0/).",
            "CC0 1.0 Universal. Statement of Purpose. ... the person associating CC0 with a Work (the \"Affirmer\") ... The proprietary rights ...",
        ] {
            assert_eq!(s(t), Ok(cc0), "{t}");
        }
        // Words that only start like a phrase do not trigger it.
        assert_eq!(
            s("Free for personal and commercial projects. CC0."),
            Ok(cc0)
        );
        assert_eq!(s("Noncommercial licence holders welcome. CC0"), Ok(cc0));
        // FE-8 L8: the negation opens `required` or `rights reserved`.
        for t in [
            "Attribution not required (CC0).",
            "No rights reserved: CC0 1.0 Universal public domain dedication",
            "Credit is not required, CC0",
        ] {
            assert_eq!(s(t), Ok(cc0), "{t}");
        }
        // ... and only those: other negations still count.
        for t in [
            "Free to use, no attribution required, CC0 1.0",
            "Not required to be credited, but not CC0.",
            "No rights here, CC0 does not apply",
        ] {
            assert_eq!(s(t), Ok(None), "{t}");
        }
    }

    /// FE-8 M4: the CC0 scan is linear in the text. The FE-8 file (`a.io/cc0 ` x 29,000, 261 KB,
    /// every match in a foreign URL, no sentence end) took 6 s in a release build; variants put
    /// every match in one token, behind a long run of separators, or after a negation.
    #[test]
    fn fe8_cc0_scan_is_linear() {
        let texts = [
            "a.io/cc0 ".repeat(29_000),
            "a.io/cc0/".repeat(29_000),
            format!("{}{}", "! ".repeat(60_000), "a.io/cc0 ".repeat(15_000)),
            "not cc0 ".repeat(30_000),
            format!("{} cc0", "x".repeat(250_000)),
            "https://example.invalid/".to_owned() + &"cc0-".repeat(60_000),
        ];
        for raw in &texts {
            let text = normalize_text(raw);
            let t = std::time::Instant::now();
            let got = suggest(&text, false);
            let ms = t.elapsed().as_millis();
            // A debug build on a shared 2-core machine: generous, but the quadratic scan took
            // minutes here.
            assert!(ms < 3_000, "{} bytes took {ms} ms", text.len());
            if raw.starts_with('x') {
                assert_eq!(got.map(|o| o.map(|(id, _)| id)), Ok(Some("CC0-1.0")));
            } else {
                assert_eq!(got.map(|o| o.map(|(id, _)| id)), Ok(None), "{}", &raw[..20]);
            }
        }
        // The cached token and the sentence starts agree with a fresh scan at every match.
        let text = normalize_text("Not this. a.io/cc0 x cc0 https://creativecommons.org/publicdomain/zero/ b.io/cc0 no cc0; cc0");
        let scan = Cc0Scan::new(&text);
        let got: Vec<(bool, bool)> = word_positions(&text, "cc0")
            .map(|at| (scan.in_foreign_url(at), scan.negated(at)))
            .collect();
        let fresh: Vec<(bool, bool)> = word_positions(&text, "cc0")
            .map(|at| {
                let s = Cc0Scan::new(&text);
                (s.in_foreign_url(at), s.negated(at))
            })
            .collect();
        assert_eq!(got, fresh);
        assert_eq!(
            got,
            vec![
                (true, false),
                (false, false),
                (true, false),
                (false, true),
                (false, false)
            ]
        );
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
