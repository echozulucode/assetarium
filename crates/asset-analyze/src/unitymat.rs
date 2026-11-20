//! Unity YAML materials (contract v5 §19.25.2): shader, keywords, colours, floats and texture
//! references (`unity-guid:<32 hex>`), old and new property layouts. Not a Unity material ->
//! `failed`, `not_unity_material`.
//! Owner: WP-72A (analyzer-engineer). Pure over bytes; limits checked before allocating.

use crate::AnalysisEnvelope;
use crate::Fetch;
use crate::Limits;

/// Facts of a Unity `.mat` file (§19.25.2); texture `found` flags come from `fetch`.
pub fn analyze_unity_mat(_bytes: &[u8], _fetch: Fetch<'_>, _limits: &Limits) -> AnalysisEnvelope {
    todo!("WP-72A: §19.25.2 unitymat::analyze_unity_mat")
}

/// Texture URIs the renderer will request (§19.25.2): `unity-guid:<32 hex>`.
pub fn deps(_bytes: &[u8], _limits: &Limits) -> Vec<String> {
    todo!("WP-72A: §19.25.2 unitymat::deps")
}
