//! Read-only MCP tools. Owner: WP-21. Contract: implementation-plan §10.
//!
//! Eight tools: `search_assets`, `get_asset`, `resolve_asset_files`, `list_packs`,
//! `list_taxonomy`, `list_folders`, `list_kits`, `find_related`. (`preview_assets` is Phase 4,
//! `tag_assets` Phase 5, `import_assets` is WP-22: none is registered here.)
//! Each returns the DTO `--json` prints, as structured content with an output schema, plus a
//! short text block. Names and tags in the text are data, exactly as in the structured content.

use asset_catalog::dto::{
    AssetDetail, FolderListingDto, Hit, KitsResponse, PacksResponse, RelatedResponse,
    ResolvedFiles, SearchResponse, TaxonomyResponse,
};
use asset_core::search::catalog::{Filters, Level, SearchRequest, StatusFilter};
use asset_core::search::lists::DEFAULT_FOLDER_ASSETS;
use asset_core::search::related::{RelatedMode, DEFAULT_RELATED_LIMIT};
use rmcp::handler::server::tool::schema_for_type;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{schemars, tool, tool_router, ErrorData};
use serde::Deserialize;

use super::{blocking, fail, structured, Server};

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
pub struct SearchParams {
    /// Query: words (all must match), "exact phrase", -exclude, globs (`*`, `?`; a glob with `/` matches paths, one without matches the asset name only), re:regex. Empty lists everything that passes the filters.
    #[serde(default)]
    pub query: String,
    /// Restrict to these packs (slugs from list_packs). Empty = all.
    #[serde(default, deserialize_with = "super::lenient::list")]
    pub packs: Vec<String>,
    /// Restrict to these kinds (model, sprite, tile, audio, ...); a parent kind such as "image" matches its children.
    #[serde(default, deserialize_with = "super::lenient::list")]
    pub kinds: Vec<String>,
    /// Restrict to these categories (see list_taxonomy).
    #[serde(default, deserialize_with = "super::lenient::list")]
    pub categories: Vec<String>,
    /// Every one of these tags must be present.
    #[serde(default, deserialize_with = "super::lenient::list")]
    pub tags: Vec<String>,
    /// Only assets that have one of these representation formats (gltf, glb, fbx, obj, png, ...). A format named here is shown even when it is hidden on this machine.
    #[serde(default, deserialize_with = "super::lenient::list")]
    pub formats: Vec<String>,
    /// Pack-relative folder prefix, e.g. "Dungeon/gltf".
    #[serde(default)]
    pub folder: Option<String>,
    /// Only rigged (true) or only unrigged (false) assets.
    #[serde(default)]
    pub rigged: Option<bool>,
    /// Only animated (true) or only static (false) assets.
    #[serde(default)]
    pub animated: Option<bool>,
    /// Results per page (1-100, default 20).
    #[serde(default)]
    pub limit: Option<u32>,
    /// nextCursor from a previous call, for the next page.
    #[serde(default)]
    pub cursor: Option<String>,
    /// Also return assets whose only formats are hidden on this machine (by default meta, txt, url and xml); default false. list_taxonomy marks the hidden formats.
    #[serde(default)]
    pub include_hidden_formats: bool,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
pub struct GetAssetParams {
    /// Asset ID (ast_xxxxxxxx) or handle (pack/alias/name; an old handle redirects).
    pub id: String,
    /// Add `analysis` from the cache: per representation, triangles, rig, clips, image size, tile grid, duration (cut at 20 KB; run `analyze` to fill it).
    #[serde(default)]
    pub include_analysis: bool,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
pub struct ResolveParams {
    /// Asset ID or handle.
    pub id: String,
    /// Representation format; default gltf, then glb, fbx, obj, then the first.
    #[serde(default)]
    pub format: Option<String>,
    /// Hash each file against the catalog (at most 256 MB per asset).
    #[serde(default)]
    pub verify: bool,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
pub struct ListTaxonomyParams {
    /// Only this facet (theme, style, colour, perspective, ...); kinds and categories are then left out.
    #[serde(default)]
    pub facet: Option<String>,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
pub struct ListFoldersParams {
    /// Pack slug (from list_packs).
    #[serde(deserialize_with = "super::lenient::req_ref")]
    pub pack: String,
    /// Pack-relative folder (default: the pack root).
    #[serde(default)]
    pub folder: Option<String>,
    /// Most assets listed for this folder (1-200, default 50).
    #[serde(default)]
    pub max_assets: Option<u32>,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
pub struct ListKitsParams {
    /// Only this pack's kits.
    #[serde(default, deserialize_with = "super::lenient::opt_ref")]
    pub pack: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum RelatedModeParam {
    /// Same pack, sub-pack and media; the same name apart from colour and variant.
    #[default]
    Family,
    /// Members of the kits that list the asset.
    Kit,
    /// The rest of its sub-pack.
    Subpack,
    /// Models and animations whose rig matches this one exactly or is compatible (one skeleton has extra joints; the missing joints are listed), animations first.
    Rig,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
pub struct FindRelatedParams {
    /// Asset ID or handle.
    pub id: String,
    /// How the assets are related (default family).
    #[serde(default)]
    pub mode: RelatedModeParam,
    /// Most related assets (1-50, default 24).
    #[serde(default)]
    pub limit: Option<u32>,
}

fn text_of_asset(a: &asset_catalog::dto::AssetHit) -> String {
    format!(
        "{} ({}) {} {} [{}] pack {}{}",
        a.name,
        a.kind,
        a.id,
        a.handle,
        a.formats.join(", "),
        a.pack,
        if a.status == "active" {
            String::new()
        } else {
            format!(" ({})", a.status)
        }
    )
}

/// The formats `search_assets` hides (contract v5 §19.25.6): this machine's hidden formats (read at
/// start-up) minus the formats named in `formats`; none with `include_hidden_formats`.
pub(crate) fn exclude_formats(hidden: &[String], formats: &[String], include: bool) -> Vec<String> {
    if include {
        Vec::new()
    } else {
        asset_catalog::reader::effective_hidden(hidden, formats)
    }
}

/// The `search_assets` note about assets left out by hidden formats (contract v5 §19.25.6):
/// "1 more asset is ..." for one, "N more assets are ..." otherwise.
pub(crate) fn hidden_note(excluded: u64, hidden: &[String]) -> Option<String> {
    (excluded > 0).then(|| {
        let (noun, verb) = if excluded == 1 {
            ("asset", "is")
        } else {
            ("assets", "are")
        };
        format!(
            "{excluded} more {noun} {verb} in formats hidden on this machine ({}); name the format in formats or pass include_hidden_formats: true.",
            hidden.join(", ")
        )
    })
}

/// The `formats:` line of `list_taxonomy` (contract v5 §19.25.6): alphabetical as the reader
/// returns them, hidden ones marked.
pub(crate) fn formats_text(formats: &[asset_catalog::dto::FormatDto]) -> String {
    formats
        .iter()
        .map(|f| {
            format!(
                "{} {}{}",
                f.name,
                f.count,
                if f.hidden { " (hidden)" } else { "" }
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn notes(text: &mut String, warnings: &[String]) {
    for w in warnings {
        text.push_str(&format!("\nnote: {w}"));
    }
}

/// The licence as the text output prints it (contract v5 §19.24.4).
fn license_text(id: Option<&str>) -> &str {
    id.unwrap_or("not recorded")
}

/// Most matches and joint names the `get_asset` rig line shows (the structured `rig` has them all).
const RIG_LINE_MATCHES: usize = 5;
const RIG_LINE_NAMES: usize = 8;

/// Up to [`RIG_LINE_NAMES`] names, then `…` when more were cut here or by the 64-name cap.
fn names_text(names: &[String], cut: bool) -> String {
    let mut shown: Vec<&str> = names
        .iter()
        .take(RIG_LINE_NAMES)
        .map(String::as_str)
        .collect();
    if names.len() > RIG_LINE_NAMES || cut {
        shown.push("…");
    }
    shown.join(", ")
}

/// The one rig line of `get_asset` (contract v5 §19.24.4), e.g. `rig rig:… (21 joints):
/// compatible with rig:aa3d… (99 assets, 97 animations; missing here: handslot.l, handslot.r)`.
/// Joint names are untrusted data, cut to a few.
/// `n` with `one` or `many` (FE-7 D4: "1 asset, 1 animation").
fn count(n: impl Into<u64>, one: &str, many: &str) -> String {
    let n = n.into();
    format!("{n} {}", if n == 1 { one } else { many })
}

pub(crate) fn rig_line(rig: &asset_catalog::dto::RigSummary) -> String {
    let mut line = format!(
        "rig {} ({}",
        rig.signature,
        count(rig.joints, "joint", "joints")
    );
    if !rig.complete {
        line.push_str(", joint list incomplete");
    }
    line.push(')');
    if rig.matches.is_empty() {
        line.push_str(": no other asset shares or fits this rig");
        return line;
    }
    let parts: Vec<String> = rig
        .matches
        .iter()
        .take(RIG_LINE_MATCHES)
        .map(|m| {
            let mut p = format!(
                "{} with {} ({}, {}",
                m.relation,
                m.signature,
                count(m.assets, "asset", "assets"),
                count(m.animations, "animation", "animations")
            );
            if !m.missing_here.is_empty() {
                p.push_str(&format!(
                    "; missing here: {}",
                    names_text(
                        &m.missing_here,
                        m.missing_truncated && m.missing_here.len() >= 64
                    )
                ));
            }
            if !m.missing_there.is_empty() {
                p.push_str(&format!(
                    "; missing there: {}",
                    names_text(
                        &m.missing_there,
                        m.missing_truncated && m.missing_there.len() >= 64
                    )
                ));
            }
            p.push(')');
            p
        })
        .collect();
    line.push_str(": ");
    line.push_str(&parts.join("; "));
    let more = rig.matches.len().saturating_sub(RIG_LINE_MATCHES);
    if more > 0 || rig.matches_truncated {
        line.push_str(&format!(
            "; {} more{}",
            more,
            if rig.matches_truncated {
                " (list cut)"
            } else {
                ""
            }
        ));
    }
    line
}

/// Which hint to add to a "not found" tool error.
fn with_hint(e: String, hint: &str) -> String {
    if e.starts_with("not found") || e.starts_with("invalid") {
        format!("{e}. {hint}")
    } else {
        e
    }
}

#[tool_router(router = read_tool_router, vis = "pub(super)")]
impl Server {
    /// Search the user's game asset packs by name, path, tags, kind and category. Returns ranked logical assets (one per model or image, however many formats it has) with ID, handle, kind, pack and formats. Assets whose only formats are hidden on this machine are left out and counted unless a format is named in formats or include_hidden_formats is true. Follow up with get_asset for details.
    #[tool(
        output_schema = schema_for_type::<SearchResponse>(),
        annotations(title = "Search assets", read_only_hint = true, idempotent_hint = true, open_world_hint = false)
    )]
    async fn search_assets(
        &self,
        Parameters(p): Parameters<SearchParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let reader = match self.state.reader().await {
            Ok(r) => r,
            Err(e) => return Ok(fail(e)),
        };
        tracing::info!(tool = "search_assets", query = %p.query, "call");
        let exclude = exclude_formats(
            self.state.cfg.hidden_formats(),
            &p.formats,
            p.include_hidden_formats,
        );
        let req = SearchRequest {
            query: p.query,
            filters: Filters {
                packs: p.packs,
                kinds: p.kinds,
                categories: p.categories,
                tags: p.tags,
                formats: p.formats,
                folder: p.folder,
                rigged: p.rigged,
                animated: p.animated,
                status: StatusFilter::Active,
                exclude_formats: exclude,
                ..Filters::default()
            },
            level: Level::Assets,
            limit: p.limit.map_or(20, |l| l as usize),
            cursor: p.cursor,
        };
        Ok(match blocking(move || reader.search(&req)).await {
            Ok(res) => {
                let mut text = String::new();
                for h in &res.hits {
                    if let Hit::Asset(a) = h {
                        text.push_str(&text_of_asset(a));
                        text.push('\n');
                    }
                }
                text.push_str(&match (&res.next_cursor, res.total) {
                    (_, 0) => "No assets found.".to_string(),
                    (Some(c), t) => {
                        format!("{} of {t} shown; more with cursor \"{c}\"", res.returned)
                    }
                    (None, t) => format!("{t} total"),
                });
                if let Some(n) = hidden_note(res.hidden_excluded, &res.hidden_formats) {
                    text.push('\n');
                    text.push_str(&n);
                }
                notes(&mut text, &res.warnings);
                structured(&res, text)
            }
            Err(e) => fail(e),
        })
    }

    /// Everything the catalog holds for one asset: representations (format, pack-relative path, size, hash), companion files, license, tags, facets, kits and status, and for a rigged model or animation its rig with the rigs it shares animations with (exact or compatible, with the missing joints). Pass an ID or a handle.
    #[tool(
        output_schema = schema_for_type::<AssetDetail>(),
        annotations(title = "Get asset", read_only_hint = true, idempotent_hint = true, open_world_hint = false)
    )]
    async fn get_asset(
        &self,
        Parameters(p): Parameters<GetAssetParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let reader = match self.state.reader().await {
            Ok(r) => r,
            Err(e) => return Ok(fail(e)),
        };
        tracing::info!(tool = "get_asset", "call");
        let id = p.id;
        let want_analysis = p.include_analysis;
        let read = move || {
            let mut d = reader.asset(&id)?;
            // contract v5 §19.24.2: always, not only with include_analysis
            d.rig = reader.asset_rig(&d.id)?;
            if want_analysis {
                d.analysis = Some(asset_catalog::analysis::asset_analysis(&reader, &d.id)?);
            }
            Ok(d)
        };
        Ok(match blocking(read).await {
            Ok(d) => {
                let mut text = format!(
                    "{} ({}) {} {} pack {} {}\nlicense: {}\nformats: {}",
                    d.name,
                    d.kind,
                    d.id,
                    d.handle,
                    d.pack,
                    d.status,
                    license_text(d.license.as_deref()),
                    d.reps
                        .iter()
                        .map(|r| r.format.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                if let Some(rig) = &d.rig {
                    text.push('\n');
                    text.push_str(&rig_line(rig));
                }
                if let Some(old) = &d.redirected_from {
                    text.push_str(&format!("\nnote: {old} is an old handle; use {}", d.handle));
                }
                if let Some(a) = &d.analysis {
                    let missing = a.reps.iter().filter(|r| r.status == "missing").count();
                    if missing > 0 {
                        text.push_str(&format!(
                            "\nnote: {missing} representation(s) are not analyzed yet (run `assetarium-cli analyze`)"
                        ));
                    }
                    if a.truncated {
                        text.push_str("\nnote: long lists in the analysis are cut");
                    }
                }
                structured(&d, text)
            }
            Err(e) => fail(with_hint(e, "search_assets finds valid IDs and handles")),
        })
    }

    /// The files of one asset in one format, with absolute paths on this machine (every path lies inside the pack's folder), their sizes, whether each exists and, with verify, whether its content matches the catalog. Use it to hand the exact files to a project. If import_assets is not listed, importing is disabled; the user can restart the server with --allow-import.
    #[tool(
        output_schema = schema_for_type::<ResolvedFiles>(),
        annotations(title = "Resolve asset files", read_only_hint = true, idempotent_hint = true, open_world_hint = false)
    )]
    async fn resolve_asset_files(
        &self,
        Parameters(p): Parameters<ResolveParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let reader = match self.state.reader().await {
            Ok(r) => r,
            Err(e) => return Ok(fail(e)),
        };
        tracing::info!(tool = "resolve_asset_files", "call");
        let (id, format, verify) = (p.id, p.format, p.verify);
        Ok(
            match blocking(move || reader.resolve_files(&id, format.as_deref(), verify)).await {
                Ok(r) => {
                    let mut text = format!("{} {} {}\n", r.handle, r.id, r.format);
                    for f in &r.files {
                        let state = match (f.exists, f.hash_ok) {
                            (false, _) => "missing",
                            (true, Some(false)) => "HASH MISMATCH",
                            (true, Some(true)) => "ok",
                            (true, None) => "exists",
                        };
                        text.push_str(&format!("{} {}: {}\n", f.role, state, f.abs));
                    }
                    structured(&r, text)
                }
                Err(e) => fail(with_hint(e, "get_asset lists the formats an asset has")),
            },
        )
    }

    /// The asset packs in the catalog: title, publisher, license, release, active asset count, whether the pack folder is on this machine, and whether its files may be committed to a repository.
    #[tool(
        output_schema = schema_for_type::<PacksResponse>(),
        annotations(title = "List packs", read_only_hint = true, idempotent_hint = true, open_world_hint = false)
    )]
    async fn list_packs(&self) -> Result<CallToolResult, ErrorData> {
        let reader = match self.state.reader().await {
            Ok(r) => r,
            Err(e) => return Ok(fail(e)),
        };
        tracing::info!(tool = "list_packs", "call");
        Ok(
            match blocking(move || reader.packs().map(|packs| (packs, reader.index_warnings())))
                .await
            {
                Ok((packs, warnings)) => {
                    let mut text = String::new();
                    for p in &packs {
                        text.push_str(&format!(
                            "{}: {} (release {}, {} assets, license: {}, {})\n",
                            p.pack,
                            p.title,
                            asset_core::types::release_label(&p.release),
                            p.assets,
                            match (&p.license, p.own) {
                                (None, true) => "own pack (none recorded)".to_owned(),
                                (Some(l), _) if p.license_detected.is_some() =>
                                    format!("{l} (detected from the pack's licence file)"),
                                (l, _) => license_text(l.as_deref()).to_owned(),
                            },
                            if p.available {
                                "available"
                            } else {
                                "not on this machine"
                            }
                        ));
                    }
                    if packs.is_empty() {
                        text.push_str("No packs in the catalog.");
                    }
                    notes(&mut text, &warnings);
                    structured(&PacksResponse { packs }, text)
                }
                Err(e) => fail(e),
            },
        )
    }

    /// The catalog's vocabulary: kinds and categories with asset counts, formats in alphabetical order with the ones hidden on this machine marked, and facet values (theme, style, colour, ...). Use it to pick filter values for search_assets.
    #[tool(
        output_schema = schema_for_type::<TaxonomyResponse>(),
        annotations(title = "List taxonomy", read_only_hint = true, idempotent_hint = true, open_world_hint = false)
    )]
    async fn list_taxonomy(
        &self,
        Parameters(p): Parameters<ListTaxonomyParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let reader = match self.state.reader().await {
            Ok(r) => r,
            Err(e) => return Ok(fail(e)),
        };
        tracing::info!(tool = "list_taxonomy", "call");
        let facet = p.facet;
        Ok(
            match blocking(move || reader.taxonomy(facet.as_deref())).await {
                Ok(t) => {
                    let mut text = format!("taxonomy {}\n", t.version);
                    if !t.kinds.is_empty() {
                        text.push_str(&format!(
                            "kinds: {}\n",
                            t.kinds
                                .iter()
                                .filter(|k| k.total > 0)
                                .map(|k| format!("{} {}", k.name, k.total))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ));
                        text.push_str(&format!(
                            "categories: {}\n",
                            t.categories
                                .iter()
                                .filter(|c| c.count > 0)
                                .map(|c| format!("{} {}", c.name, c.count))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ));
                    }
                    if !t.formats.is_empty() {
                        text.push_str(&format!("formats: {}\n", formats_text(&t.formats)));
                    }
                    for f in &t.facets {
                        text.push_str(&format!(
                            "facet {}: {}\n",
                            f.name,
                            f.values
                                .iter()
                                .map(|v| format!("{} {}", v.value, v.count))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ));
                    }
                    structured(&t, text)
                }
                Err(e) => fail(e),
            },
        )
    }

    /// Browse one pack by folder: its subfolders (with asset counts) and the assets directly in the folder. Paths are pack-relative.
    #[tool(
        output_schema = schema_for_type::<FolderListingDto>(),
        annotations(title = "List folders", read_only_hint = true, idempotent_hint = true, open_world_hint = false)
    )]
    async fn list_folders(
        &self,
        Parameters(p): Parameters<ListFoldersParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let reader = match self.state.reader().await {
            Ok(r) => r,
            Err(e) => return Ok(fail(e)),
        };
        tracing::info!(tool = "list_folders", "call");
        let max = p.max_assets.map_or(DEFAULT_FOLDER_ASSETS, |m| m as usize);
        let (pack, folder) = (p.pack, p.folder);
        Ok(
            match blocking(move || reader.folders(&pack, folder.as_deref(), max)).await {
                Ok(l) => {
                    let mut text = format!("{}:{}\n", l.pack, l.folder);
                    for s in &l.subfolders {
                        text.push_str(&format!("  {}/ ({} assets)\n", s.name, s.assets));
                    }
                    for a in &l.assets {
                        text.push_str(&format!(
                            "  {} {} {} [{}]\n",
                            a.name,
                            a.id,
                            a.kind,
                            a.formats.join(", ")
                        ));
                    }
                    if l.subfolders_truncated {
                        text.push_str(&format!("{} subfolders in all\n", l.subfolders_total));
                    }
                    if l.assets_truncated {
                        text.push_str(&format!(
                            "{} assets in all; raise max_assets or search\n",
                            l.assets_total
                        ));
                    }
                    structured(&l, text)
                }
                Err(e) => fail(with_hint(e, "list_packs shows the pack slugs")),
            },
        )
    }

    /// Kits (hand-authored sets of assets that belong together, such as a dungeon wall set): name, pack, title and member count.
    #[tool(
        output_schema = schema_for_type::<KitsResponse>(),
        annotations(title = "List kits", read_only_hint = true, idempotent_hint = true, open_world_hint = false)
    )]
    async fn list_kits(
        &self,
        Parameters(p): Parameters<ListKitsParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let reader = match self.state.reader().await {
            Ok(r) => r,
            Err(e) => return Ok(fail(e)),
        };
        tracing::info!(tool = "list_kits", "call");
        let pack = p.pack;
        Ok(match blocking(move || reader.kits(pack.as_deref())).await {
            Ok(r) => {
                let mut text = String::new();
                for k in &r.kits {
                    text.push_str(&format!(
                        "{}/{}: {} ({} members)\n",
                        k.pack,
                        k.kit,
                        k.title.as_deref().unwrap_or("untitled"),
                        k.members
                    ));
                }
                if r.kits.is_empty() {
                    text.push_str("No kits.");
                }
                notes(&mut text, &r.warnings);
                structured(&r, text)
            }
            Err(e) => fail(with_hint(e, "list_packs shows the pack slugs")),
        })
    }

    /// Assets related to one asset: other variants of its family (same name apart from colour and variant), members of its kits, the rest of its sub-pack, or (mode rig) the models and animations whose rig matches its rig exactly or is compatible, animations first, each with the joints missing on either side.
    #[tool(
        output_schema = schema_for_type::<RelatedResponse>(),
        annotations(title = "Find related assets", read_only_hint = true, idempotent_hint = true, open_world_hint = false)
    )]
    async fn find_related(
        &self,
        Parameters(p): Parameters<FindRelatedParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let reader = match self.state.reader().await {
            Ok(r) => r,
            Err(e) => return Ok(fail(e)),
        };
        tracing::info!(tool = "find_related", "call");
        let mode = match p.mode {
            RelatedModeParam::Family => RelatedMode::Family,
            RelatedModeParam::Kit => RelatedMode::Kit,
            RelatedModeParam::Subpack => RelatedMode::Subpack,
            RelatedModeParam::Rig => RelatedMode::Rig,
        };
        let limit = p.limit.map_or(DEFAULT_RELATED_LIMIT, |l| l as usize);
        let id = p.id;
        Ok(
            match blocking(move || reader.related(&id, mode, limit)).await {
                Ok(r) => {
                    let mut text = String::new();
                    for a in &r.related {
                        text.push_str(&format!("{}: {}\n", text_of_asset(&a.hit), a.why));
                    }
                    text.push_str(&format!(
                        "{} of {} related ({})",
                        r.related.len(),
                        r.total,
                        r.mode
                    ));
                    if r.total == 0 && r.mode == "rig" {
                        text.push_str("\nnote: no other asset shares or fits this asset's rig (an asset without a rig has none; rigs come from `assetarium-cli analyze`)");
                    }
                    structured(&r, text)
                }
                Err(e) => fail(with_hint(e, "search_assets finds valid IDs and handles")),
            },
        )
    }
}
