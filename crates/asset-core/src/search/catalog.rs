//! In-memory catalog snapshot and search API. Owner: WP-17. Contract: implementation-plan §7.

/// Asset-level (default) or file-level results.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    #[default]
    Assets,
    Files,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusFilter {
    #[default]
    Active,
    Tombstoned,
    Any,
}

/// OR within one field, AND across fields.
#[derive(Clone, Debug, Default)]
pub struct Filters {
    pub packs: Vec<String>,
    pub subpacks: Vec<String>,
    pub kinds: Vec<String>,
    pub categories: Vec<String>,
    /// All must match.
    pub tags: Vec<String>,
    pub formats: Vec<String>,
    pub rigged: Option<bool>,
    pub animated: Option<bool>,
    /// RelPath prefix; matches any representation.
    pub folder: Option<String>,
    pub licenses: Vec<String>,
    pub tile_size: Option<u32>,
    pub facets: Vec<(String, String)>,
    pub status: StatusFilter,
}

#[derive(Clone, Debug)]
pub struct SearchRequest {
    pub query: String,
    pub filters: Filters,
    pub level: Level,
    /// 1..=100, default 20.
    pub limit: usize,
    pub cursor: Option<String>,
}

#[derive(Clone, Debug)]
pub struct SearchPage<H> {
    pub total: usize,
    pub hits: Vec<H>,
    pub next_cursor: Option<String>,
}
