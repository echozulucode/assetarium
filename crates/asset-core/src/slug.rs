//! Slugs and handle names. Owner: WP-11. Contract: implementation-plan §3 (Slug, Handles).

use unicode_normalization::UnicodeNormalization;

/// Max characters of a handle name (room for a `-N` suffix inside the 96 limit).
const HANDLE_NAME_MAX: usize = 92;

/// NFC, lowercase, each run of characters outside `allowed` becomes one `-`, then trim `-`.
fn slug_with(s: &str, allowed: impl Fn(char) -> bool) -> String {
    let lowered: String = s.nfc().collect::<String>().to_lowercase();
    let mut out = String::with_capacity(lowered.len());
    let mut in_run = false;
    for c in lowered.chars() {
        if allowed(c) {
            out.push(c);
            in_run = false;
        } else if !in_run {
            out.push('-');
            in_run = true;
        }
    }
    out.trim_matches('-').to_owned()
}

/// S1 rule: NFC, lowercase, non-alphanumerics -> `-`, trimmed.
pub fn slugify(s: &str) -> String {
    slug_with(s, |c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

/// Handle name from a logical stem (§3 Handles): NFC, lowercase, runs outside `[a-z0-9_.-]` -> `-`,
/// trimmed, truncated to 92 characters; empty -> `a-<last 4 chars of the ID>`.
///
/// `id_suffix` is the asset ID (or its tail); its last 4 characters are used.
pub fn handle_name(stem: &str, id_suffix: &str) -> String {
    let slug = slug_with(stem, |c| {
        c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '.' | '-')
    });
    let truncated: String = slug.chars().take(HANDLE_NAME_MAX).collect();
    let name = truncated.trim_end_matches('-');
    if name.is_empty() {
        let n = id_suffix.chars().count();
        let tail: String = id_suffix.chars().skip(n.saturating_sub(4)).collect();
        format!("a-{tail}")
    } else {
        name.to_owned()
    }
}

/// `base` if never issued, else `base-2`, `base-3`, ... the first one `issued` does not claim.
/// `issued` must cover every handle ever issued, current or old, in any pack (I1).
pub fn next_free_handle(base: &str, issued: &impl Fn(&str) -> bool) -> String {
    if !issued(base) {
        return base.to_owned();
    }
    (2u64..)
        .map(|n| format!("{base}-{n}"))
        .find(|c| !issued(c))
        .expect("u64 range is not exhausted")
}
