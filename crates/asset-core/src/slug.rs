//! Slugs and handle names. Owner: WP-11. Contract: implementation-plan §3 (Slug, Handles).

/// S1 rule: NFC, lowercase, non-alphanumerics -> `-`, trimmed.
pub fn slugify(s: &str) -> String {
    todo!("WP-11")
}

/// Handle name from a logical stem (§3 Handles): NFC, lowercase, runs outside `[a-z0-9_.-]` -> `-`,
/// trimmed, truncated to 92 characters; empty -> `a-<last 4 chars of the ID>`.
pub fn handle_name(stem: &str, id_suffix: &str) -> String {
    todo!("WP-11")
}
