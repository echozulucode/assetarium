//! `tag_assets` (opt-in `--allow-tagging`). Owner: WP-53. Contract: §10, §17 (moved to Phase 5),
//! §19.4.5. Registered only when enabled; absent from `tools/list` otherwise.

use asset_catalog::tagging::{TagRequest, TagResult};
use rmcp::handler::server::tool::schema_for_type;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router, ErrorData};

use super::{blocking, fail, structured, Server};

#[tool_router(router = tag_tool_router, vis = "pub(super)")]
impl Server {
    /// Add or remove the user's own tags (and optionally set category or kind, using list_taxonomy terms) on up to 500 assets. Writes the catalog's tags.yaml overlay, which always wins over rules and model labels.
    #[tool(
        output_schema = schema_for_type::<TagResult>(),
        annotations(title = "Tag assets", read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn tag_assets(
        &self,
        Parameters(req): Parameters<TagRequest>,
    ) -> Result<CallToolResult, ErrorData> {
        let cfg = self.state.cfg.clone();
        tracing::info!(tool = "tag_assets", ids = req.ids.len(), "call");
        Ok(
            match blocking(move || asset_catalog::tagging::tag(&cfg, &req)).await {
                Ok(r) => {
                    let text = format!(
                        "{} asset(s) updated, {} not found, files: {}",
                        r.updated.len(),
                        r.not_found.len(),
                        if r.files.is_empty() {
                            "none changed".to_owned()
                        } else {
                            r.files.join(", ")
                        }
                    );
                    structured(&r, text)
                }
                Err(e) => fail(e),
            },
        )
    }
}
