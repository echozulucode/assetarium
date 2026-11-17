//! Ranking (Iconarium weights) and the glob literal prefilter. Owner: WP-17. Contract: implementation-plan §7 (Fields and ranking).
//!
//! Matching and ranking (Iconarium plan §17), ported from Iconarium 0f051f3
//! `svg-core/src/search/ranking.rs` via the S5 port.
//!
//! Field priority: exact filename/stem (whole query) > filename word > filename
//! substring > path > title > visible text > description > IDs/classes.
//!
//! An asset's score is the sum over query terms of the best field weight that term
//! hits, plus bonuses (exact stem, phrase adjacency), minus a tiny penalty for deep or
//! long paths. Scores are integers (`weight * SCALE - penalty`) so ordering is exact
//! and deterministic; remaining ties are broken by relative path by the caller.

use memchr::memmem::Finder;
use regex::{Regex, RegexBuilder};

// Changes from the S5 port: error type is `CoreError::Query`; the glob literal prefilter ("a2")
// is always on; the exact bonus drops Iconarium's hard-coded `" svg"` and instead accepts the
// stem or the stem plus one of the entry's extensions (`Fields::exts`); path globs and `re:`
// see every representation path of an asset (the path slot holds one path per line).
// Field mapping (§7): filename = asset name (files level: file name); path = representation
// paths; title = pack title + sub-pack alias/title; text = tags; desc = kind, category, facet
// values; ids = asset ID and handle.
use crate::error::CoreError;

pub type Result<T> = std::result::Result<T, CoreError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchField {
    Filename,
    Path,
    Title,
    Text,
    Desc,
    IdClass,
}

use super::query::{ParsedQuery, TermKind};

impl MatchField {
    pub fn as_str(self) -> &'static str {
        match self {
            MatchField::Filename => "filename",
            MatchField::Path => "path",
            MatchField::Title => "title",
            MatchField::Text => "tags",
            MatchField::Desc => "description",
            MatchField::IdClass => "id",
        }
    }
}

// ---- weights (score units) ----
/// Whole query equals the file stem / filename (separators `-_. ` ignored).
pub const W_EXACT: u32 = 1000;
/// Term equals a complete filename word.
pub const W_FILENAME_WORD: u32 = 60;
/// Term starts at a filename word boundary.
pub const W_FILENAME_PREFIX: u32 = 52;
/// Term occurs anywhere in the filename.
pub const W_FILENAME_SUB: u32 = 45;
pub const W_PATH: u32 = 30;
pub const W_TITLE: u32 = 20;
pub const W_TEXT: u32 = 15;
pub const W_DESC: u32 = 10;
pub const W_IDS: u32 = 5;
/// Extra when one term (of several) equals the whole stem.
pub const W_STEM_TERM: u32 = 10;
/// Multi-term queries whose terms appear adjacent (as a phrase) in one field get
/// `PHRASE_MULT * field_weight` extra.
pub const PHRASE_MULT: u32 = 4;
/// Score units are multiplied by this; the path penalty stays below it.
pub const SCALE: i64 = 100;
const MAX_PENALTY: i64 = SCALE - 1;

/// Max snippet length in characters (including ellipses).
pub const SNIPPET_MAX_CHARS: usize = 120;

/// Borrowed, pre-lowercased searchable fields of one asset.
/// Content fields are whitespace-collapsed (see `query::normalize_text`).
#[derive(Debug, Clone, Copy)]
pub struct Fields<'a> {
    /// All fields below joined by `'\n'` (no field contains `'\n'`). Used as a single-pass
    /// prefilter before per-field checks.
    pub all: &'a str,
    pub name: &'a str,
    /// Stem with separator runs (`-_. ` and whitespace) replaced by single spaces.
    pub stem_norm: &'a str,
    pub path: &'a str,
    pub title: &'a str,
    pub text: &'a str,
    pub desc: &'a str,
    pub ids: &'a str,
    /// Extensions of the entry's files, lower-case, separated by single spaces.
    pub exts: &'a str,
}

/// Lower-case, map separators (`-`, `_`, `.`, whitespace) to single spaces, trim.
pub fn separator_normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut pending = false;
    for c in s.chars() {
        if c == '-' || c == '_' || c == '.' || c.is_whitespace() {
            pending = !out.is_empty();
            continue;
        }
        if pending {
            out.push(' ');
            pending = false;
        }
        out.extend(c.to_lowercase());
    }
    out
}

#[inline]
fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b >= 0x80
}

/// Best filename weight for a substring needle, if it occurs.
#[inline]
fn filename_weight(name: &str, finder: &Finder<'_>) -> Option<u32> {
    let hay = name.as_bytes();
    let n = finder.needle().len();
    let mut best: Option<u32> = None;
    for pos in finder.find_iter(hay) {
        let start_b = pos == 0 || !is_word_byte(hay[pos - 1]);
        let end = pos + n;
        let end_b = end >= hay.len() || !is_word_byte(hay[end]);
        let w = match (start_b, end_b) {
            (true, true) => return Some(W_FILENAME_WORD),
            (true, false) => W_FILENAME_PREFIX,
            _ => W_FILENAME_SUB,
        };
        best = Some(best.map_or(w, |b: u32| b.max(w)));
    }
    best
}

fn field_weight(f: MatchField) -> u32 {
    match f {
        MatchField::Filename => W_FILENAME_WORD,
        MatchField::Path => W_PATH,
        MatchField::Title => W_TITLE,
        MatchField::Text => W_TEXT,
        MatchField::Desc => W_DESC,
        MatchField::IdClass => W_IDS,
    }
}

/// Content fields in priority order.
const CONTENT: [MatchField; 4] = [
    MatchField::Title,
    MatchField::Text,
    MatchField::Desc,
    MatchField::IdClass,
];

impl<'a> Fields<'a> {
    #[inline]
    pub fn content(&self, f: MatchField) -> &'a str {
        match f {
            MatchField::Title => self.title,
            MatchField::Text => self.text,
            MatchField::Desc => self.desc,
            MatchField::IdClass => self.ids,
            MatchField::Path => self.path,
            MatchField::Filename => self.name,
        }
    }
}

/// One compiled include/exclude term.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)] // a handful per query; keep the hot Finder inline
enum Matcher {
    Plain(Finder<'static>),
    /// Glob compiled to a regex, matched against the lower-cased filename.
    Name(regex::bytes::Regex, Option<Finder<'static>>),
    /// Glob compiled to a regex, matched against the lower-cased relative path.
    Path(regex::bytes::Regex, Option<Finder<'static>>),
}

impl Matcher {
    /// Best (weight, field) this matcher hits, in priority order.
    #[inline]
    fn best(&self, f: &Fields<'_>) -> Option<(u32, MatchField)> {
        match self {
            Matcher::Plain(fd) => {
                // Terms never contain '\n', so a miss on the joined string is a miss everywhere.
                fd.find(f.all.as_bytes())?;
                if let Some(w) = filename_weight(f.name, fd) {
                    return Some((w, MatchField::Filename));
                }
                let b = |s: &str| fd.find(s.as_bytes()).is_some();
                if b(f.path) {
                    Some((W_PATH, MatchField::Path))
                } else if b(f.title) {
                    Some((W_TITLE, MatchField::Title))
                } else if b(f.text) {
                    Some((W_TEXT, MatchField::Text))
                } else if b(f.desc) {
                    Some((W_DESC, MatchField::Desc))
                } else if b(f.ids) {
                    Some((W_IDS, MatchField::IdClass))
                } else {
                    None
                }
            }
            Matcher::Name(re, lit) => {
                // a2 prefilter (S5): a glob can only match if its longest literal run occurs.
                if let Some(l) = lit {
                    l.find(f.name.as_bytes())?;
                }
                re.is_match(f.name.as_bytes())
                    .then_some((W_FILENAME_WORD, MatchField::Filename))
            }
            Matcher::Path(re, lit) => {
                if let Some(l) = lit {
                    l.find(f.path.as_bytes())?;
                }
                // One representation path per line: a glob must match one whole path.
                f.path
                    .split('\n')
                    .any(|line| re.is_match(line.as_bytes()))
                    .then_some((W_PATH, MatchField::Path))
            }
        }
    }
}

/// Longest run of literal characters of a (lower-cased) glob, or empty when the
/// pattern has braces/escapes (a literal inside `{a,b}` is not required). Bracket classes are skipped.
pub fn glob_literal(pat: &str) -> String {
    if pat.contains('{') || pat.contains('\\') {
        return String::new();
    }
    let (mut best, mut cur, mut in_class) = (String::new(), String::new(), false);
    for c in pat.chars() {
        if in_class {
            if c == ']' {
                in_class = false;
            }
            continue;
        }
        if matches!(c, '*' | '?' | '[') {
            if cur.chars().count() > best.chars().count() {
                best = std::mem::take(&mut cur);
            } else {
                cur.clear();
            }
            in_class = c == '[';
        } else {
            cur.push(c);
        }
    }
    if cur.chars().count() > best.chars().count() {
        best = cur;
    }
    best
}

fn glob_finder(pat: &str) -> Option<Finder<'static>> {
    let l = glob_literal(pat);
    (l.chars().count() >= 2).then(|| Finder::new(l.as_bytes()).into_owned())
}

fn compile_glob(pattern: &str, path: bool) -> Result<regex::bytes::Regex> {
    // Path globs are anchored at any directory unless they start with '/'.
    let pat = if path {
        if let Some(rest) = pattern.strip_prefix('/') {
            rest.to_string()
        } else if pattern.starts_with("**") {
            pattern.to_string()
        } else {
            format!("**/{pattern}")
        }
    } else {
        pattern.to_string()
    };
    let glob = globset::GlobBuilder::new(&pat)
        .case_insensitive(true)
        .literal_separator(true)
        .backslash_escape(true)
        .build()
        .map_err(|e| CoreError::Query(format!("invalid glob '{pattern}': {e}")))?;
    regex::bytes::Regex::new(glob.regex())
        .map_err(|e| CoreError::Query(format!("invalid glob '{pattern}': {e}")))
}

/// A query ready to be evaluated against many assets.
#[derive(Debug)]
pub struct CompiledQuery {
    include: Vec<Matcher>,
    /// Indices into `include` that are plain terms (for explanations), with their text.
    plain_texts: Vec<(usize, String)>,
    exclude: Vec<Matcher>,
    regex: Option<Regex>,
    /// Multi-term phrase (plain include terms joined by spaces).
    phrase: Option<Finder<'static>>,
    /// Separator-normalized phrase for comparing with the stem.
    phrase_sep: Option<String>,
    /// Separator-normalized whole query for the exact-stem bonus.
    exact: Option<String>,
    /// Plain terms, separator-normalized, for the stem-term bonus.
    stem_terms: Vec<String>,
}

impl CompiledQuery {
    /// Compile a parsed query. `Ok(None)` means "empty query" (list everything).
    pub fn compile(parsed: &ParsedQuery) -> Result<Option<Self>> {
        let mut q = CompiledQuery {
            include: Vec::new(),
            plain_texts: Vec::new(),
            exclude: Vec::new(),
            regex: None,
            phrase: None,
            phrase_sep: None,
            exact: None,
            stem_terms: Vec::new(),
        };
        match parsed {
            ParsedQuery::Empty => return Ok(None),
            ParsedQuery::Regex(pat) => {
                let re = RegexBuilder::new(pat)
                    .case_insensitive(true)
                    .multi_line(true)
                    .size_limit(10 * (1 << 20))
                    .build()
                    .map_err(|e| CoreError::Query(format!("invalid regular expression: {e}")))?;
                q.regex = Some(re);
            }
            ParsedQuery::Terms(terms) => {
                let mut plain_inc: Vec<&str> = Vec::new();
                let mut all_plain = true;
                for t in terms {
                    let m = match t.kind {
                        TermKind::Plain => {
                            Matcher::Plain(Finder::new(t.text.as_bytes()).into_owned())
                        }
                        TermKind::GlobName => {
                            Matcher::Name(compile_glob(&t.text, false)?, glob_finder(&t.text))
                        }
                        TermKind::GlobPath => {
                            Matcher::Path(compile_glob(&t.text, true)?, glob_finder(&t.text))
                        }
                    };
                    if t.negated {
                        q.exclude.push(m);
                    } else {
                        if t.kind == TermKind::Plain {
                            q.plain_texts.push((q.include.len(), t.text.clone()));
                            plain_inc.push(&t.text);
                            q.stem_terms.push(separator_normalize(&t.text));
                        } else {
                            all_plain = false;
                        }
                        q.include.push(m);
                    }
                }
                if !plain_inc.is_empty() {
                    let joined = plain_inc.join(" ");
                    if all_plain {
                        let ex = separator_normalize(&joined);
                        if !ex.is_empty() {
                            q.exact = Some(ex);
                        }
                    }
                    if plain_inc.len() >= 2 {
                        q.phrase_sep = Some(separator_normalize(&joined));
                        q.phrase = Some(Finder::new(joined.as_bytes()).into_owned());
                    }
                }
                if q.stem_terms.len() < 2 {
                    q.stem_terms.clear(); // single-term stem equality is covered by the exact bonus
                }
            }
        }
        Ok(Some(q))
    }

    /// Plain (substring) include terms, lower-cased, for building snippets.
    pub fn plain_terms(&self) -> impl Iterator<Item = &str> {
        self.plain_texts.iter().map(|(_, t)| t.as_str())
    }

    /// Score for one asset, or `None` if it does not match.
    #[inline]
    pub fn score(&self, f: &Fields<'_>, penalty: i64) -> Option<i64> {
        let mut s: u32 = 0;
        if let Some(re) = &self.regex {
            s = self.regex_best(re, f)?.0;
        } else {
            for m in &self.include {
                s += m.best(f)?.0;
            }
            for m in &self.exclude {
                if m.best(f).is_some() {
                    return None;
                }
            }
            if self.include.is_empty() {
                return Some(0); // exclusion-only query: keep pure path order
            }
            s += self.bonus(f);
        }
        Some(s as i64 * SCALE - penalty.clamp(0, MAX_PENALTY))
    }

    /// The highest-priority field the query matched (any field, including filename and
    /// path), or `None` if the asset does not match.
    pub fn primary_field(&self, f: &Fields<'_>) -> Option<MatchField> {
        if let Some(re) = &self.regex {
            return Some(self.regex_best(re, f)?.1);
        }
        let mut best: Option<(u32, MatchField)> = None;
        for m in &self.include {
            let hit = m.best(f)?;
            if best.is_none_or(|b| hit.0 > b.0) {
                best = Some(hit);
            }
        }
        if self.exclude.iter().any(|m| m.best(f).is_some()) {
            return None;
        }
        best.map(|b| b.1)
    }

    fn bonus(&self, f: &Fields<'_>) -> u32 {
        let mut b = 0;
        if let Some(ex) = &self.exact {
            let stem = f.stem_norm;
            // The separator-normalized file name is "<stem> <ext>".
            let full = ex.len() > stem.len() + 1
                && ex.starts_with(stem)
                && ex.as_bytes()[stem.len()] == b' '
                && f.exts
                    .split(' ')
                    .any(|e| !e.is_empty() && &ex[stem.len() + 1..] == e);
            if ex == stem || full {
                b += W_EXACT;
            }
        }
        for t in &self.stem_terms {
            if t == f.stem_norm {
                b += W_STEM_TERM;
            }
        }
        if let Some(p) = &self.phrase {
            let in_name = self
                .phrase_sep
                .as_deref()
                .map(|ps| !ps.is_empty() && f.stem_norm.contains(ps))
                .unwrap_or(false);
            let w = if in_name {
                W_FILENAME_WORD
            } else if p.find(f.path.as_bytes()).is_some() {
                W_PATH
            } else {
                CONTENT
                    .iter()
                    .find(|&&fl| p.find(f.content(fl).as_bytes()).is_some())
                    .map(|&fl| field_weight(fl))
                    .unwrap_or(0)
            };
            b += w * PHRASE_MULT;
        }
        b
    }

    fn regex_best(&self, re: &Regex, f: &Fields<'_>) -> Option<(u32, MatchField)> {
        // Multi-line mode: '^'/'$' anchor at field boundaries and '.' never crosses one,
        // so a miss on the joined string is a miss in every field — except that the
        // filename is a suffix of the path line, so a '^'-anchored pattern can match the
        // filename without matching any line start. Skip the prefilter for those.
        if !re.as_str().contains('^') && !re.is_match(f.all) {
            return None;
        }
        if re.is_match(f.name) {
            Some((W_FILENAME_SUB, MatchField::Filename))
        } else if re.is_match(f.path) {
            Some((W_PATH, MatchField::Path))
        } else {
            CONTENT
                .iter()
                .find(|&&fl| re.is_match(f.content(fl)))
                .map(|&fl| (field_weight(fl), fl))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::query::parse;

    struct Row {
        lc: String,
    }

    fn fields<'a>(
        r: &'a Row,
        name: &'a str,
        path: &'a str,
        title: &'a str,
        exts: &'a str,
    ) -> Fields<'a> {
        Fields {
            all: &r.lc,
            name,
            stem_norm: name,
            path,
            title,
            text: "",
            desc: "",
            ids: "",
            exts,
        }
    }

    fn score(q: &str, name: &str, stem_norm: &str, path: &str, exts: &str) -> Option<i64> {
        let cq = CompiledQuery::compile(&parse(q)).unwrap().unwrap();
        let row = Row {
            lc: format!("{name}\n{path}"),
        };
        let mut f = fields(&row, name, path, "", exts);
        f.stem_norm = stem_norm;
        cq.score(&f, 0)
    }

    #[test]
    fn exact_beats_prefix_beats_substring() {
        let exact = score("banner", "banner", "banner", "a/banner.fbx", "fbx").unwrap();
        let word = score(
            "banner",
            "banner_blue",
            "banner blue",
            "a/banner_blue.fbx",
            "fbx",
        )
        .unwrap();
        let prefix = score(
            "ban",
            "banner_blue",
            "banner blue",
            "a/banner_blue.fbx",
            "fbx",
        )
        .unwrap();
        let sub = score(
            "nner",
            "banner_blue",
            "banner blue",
            "a/banner_blue.fbx",
            "fbx",
        )
        .unwrap();
        assert!(
            exact > word && word > prefix && prefix > sub,
            "{exact} {word} {prefix} {sub}"
        );
        assert_eq!(exact, (W_EXACT + W_FILENAME_WORD) as i64 * SCALE);
    }

    #[test]
    fn exact_bonus_accepts_stem_plus_extension_without_svg() {
        let plain = score(
            "banner_blue",
            "banner_blue",
            "banner blue",
            "x/banner_blue.fbx",
            "fbx gltf",
        )
        .unwrap();
        let with_ext = score(
            "banner_blue.gltf",
            "banner_blue",
            "banner blue",
            "x/banner_blue.fbx",
            "fbx gltf",
        );
        // "banner_blue.gltf" is one plain term: it is not a substring of the name, so no hit, but the
        // spaced form of stem + extension earns the exact bonus when it does match somewhere.
        assert!(plain >= W_EXACT as i64 * SCALE);
        assert!(with_ext.is_none());
        let spaced = score(
            "\"banner blue gltf\"",
            "banner blue gltf",
            "banner blue",
            "x/y.fbx",
            "gltf",
        )
        .unwrap();
        assert!(spaced >= W_EXACT as i64 * SCALE);
        // " svg" is not special any more.
        let svg = score(
            "\"banner blue svg\"",
            "banner blue svg",
            "banner blue",
            "x/y.fbx",
            "fbx",
        );
        assert!(svg.unwrap() < W_EXACT as i64 * SCALE);
    }

    #[test]
    fn path_glob_matches_any_representation_line() {
        let path = "pack/fbx/a.fbx\npack/gltf/a.gltf";
        assert!(score("gltf/*.gltf", "a", "a", path, "fbx gltf").is_some());
        assert!(score("fbx/*.gltf", "a", "a", path, "fbx gltf").is_none());
        // a glob never spans two paths
        assert!(score("pack/**/a.gltf", "a", "a", path, "fbx gltf").is_some());
        assert!(score("fbx/a.fbx*gltf/a.gltf", "a", "a", path, "fbx gltf").is_none());
    }

    #[test]
    fn glob_prefilter_is_conservative() {
        assert_eq!(glob_literal("net/*sw*.svg"), "net/");
        assert_eq!(glob_literal("*.{png,jpg}"), "");
        assert_eq!(glob_literal("a[bc]def?"), "def");
        // a glob with a short or no literal still matches
        assert!(score("*.fbx", "a.fbx", "a", "x/a.fbx", "fbx").is_some());
        // an asset name has no extension: a name glob sees the name only
        assert!(score("*.fbx", "a", "a", "x/a.fbx", "fbx").is_none());
        assert!(score("a?", "ab", "ab", "x/ab.fbx", "fbx").is_some());
    }

    #[test]
    fn exclusion_and_regex() {
        assert!(score(
            "banner -blue",
            "banner_blue",
            "banner blue",
            "p/banner_blue.fbx",
            "fbx"
        )
        .is_none());
        assert!(score(
            "banner -red",
            "banner_blue",
            "banner blue",
            "p/banner_blue.fbx",
            "fbx"
        )
        .is_some());
        assert!(score(
            "re:ban+er_b",
            "banner_blue",
            "banner blue",
            "p/banner_blue.fbx",
            "fbx"
        )
        .is_some());
        assert!(CompiledQuery::compile(&parse("re:(")).is_err());
        assert!(CompiledQuery::compile(&parse("*[")).is_err());
    }
}
