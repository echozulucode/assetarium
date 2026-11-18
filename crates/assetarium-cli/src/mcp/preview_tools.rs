//! `preview_assets` and the thumbnail resources (contract v5 §19.3.7). Owner: WP-43.
//!
//! `preview_assets` returns one numbered contact-sheet PNG (image content block), a text legend and
//! `PreviewLegend` as structured content. Resources `assetarium://asset/{id}/thumb/{size}` return
//! one cached-or-rendered thumbnail (PNG, size 64-512) as a blob. Always registered (read-only).

use asset_catalog::preview::{PreviewBackground, PreviewLegend};
use rmcp::handler::server::tool::schema_for_type;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ReadResourceResult, ResourceTemplate};
use rmcp::{schemars, tool, tool_router, ErrorData};
use serde::Deserialize;

use super::Server;

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
pub struct PreviewParams {
    /// Asset IDs or handles from search_assets (1-48). Cells are numbered in this order.
    pub ids: Vec<String>,
    /// Cell size in pixels: 64-256 (default 128); up to 512 when previewing one asset.
    #[serde(default)]
    pub cell: Option<u32>,
    /// checker (default), white, dark or transparent.
    #[serde(default)]
    pub background: Option<PreviewBackground>,
    /// Draw cell numbers (default true).
    #[serde(default)]
    pub labels: Option<bool>,
}

#[tool_router(router = preview_tool_router, vis = "pub(super)")]
impl Server {
    /// See assets: one contact-sheet image with numbered cells (3D models rendered from a three-quarter view, images scaled, audio as a waveform, fonts as a sample) plus a legend mapping cell numbers to asset IDs. Use it to choose between 6-24 candidates by eye.
    #[tool(
        output_schema = schema_for_type::<PreviewLegend>(),
        annotations(title = "Preview assets", read_only_hint = true, idempotent_hint = true, open_world_hint = false)
    )]
    async fn preview_assets(
        &self,
        Parameters(p): Parameters<PreviewParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let PreviewParams {
            ids,
            cell,
            background,
            labels,
        } = p;
        let _ = (ids, cell, background, labels);
        todo!("WP-43")
    }
}

/// Resource templates this server lists.
pub(super) fn resource_templates() -> Vec<ResourceTemplate> {
    vec![
        ResourceTemplate::new("assetarium://asset/{id}/thumb/{size}", "asset-thumb")
            .with_title("Asset thumbnail")
            .with_description("Thumbnail of an asset as PNG, longest side {size} px (64-512)")
            .with_mime_type("image/png"),
    ]
}

/// `(id, size)` from `assetarium://asset/{id}/thumb/{size}`.
pub(super) fn parse_thumb_uri(uri: &str) -> Option<(String, u32)> {
    let rest = uri.strip_prefix("assetarium://asset/")?;
    let (id, size) = rest.split_once("/thumb/")?;
    if id.is_empty() || id.contains('/') {
        return None;
    }
    Some((id.to_owned(), size.parse().ok()?))
}

/// Read one thumbnail resource.
pub(super) async fn read_thumb(
    server: &Server,
    uri: &str,
) -> Result<ReadResourceResult, ErrorData> {
    let _ = (server, parse_thumb_uri(uri));
    todo!("WP-43")
}
