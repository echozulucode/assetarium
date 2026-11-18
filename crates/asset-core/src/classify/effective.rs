//! Effective labels per asset (§12.2, §19.4.5): `tags.yaml` > accepted LLM > rules (higher `conf`,
//! then rule precedence) > publisher > fact. Called by the index build. Owner: WP-51.

use std::collections::BTreeMap;

use super::overlay::Override;
use super::Label;

/// One `tags` / `facets` row source, as the index `tags.source` CHECK allows.
pub type Source = &'static str;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Effective {
    pub kind: String,
    pub category: Option<String>,
    /// `(name, value, source)`
    pub facets: Vec<(String, String, Source)>,
    /// `(tag, source, confidence, provisional)`; union of sources minus override removals.
    pub tags: Vec<(String, Source, Option<f32>, bool)>,
    /// True when the category is provisional (folder-role-only rule or un-accepted LLM).
    pub provisional: bool,
    /// Confidence of the winning category (1.0 for an override).
    pub conf: f32,
}

pub struct Inputs<'a> {
    pub tier0_kind: &'a str,
    pub fact_facets: &'a [(String, String)],
    pub rules: Option<&'a Label>,
    pub llm: Option<&'a Label>,
    /// The LLM file's header has `accepted`.
    pub llm_accepted: bool,
    pub overlay: Option<&'a Override>,
    /// Kind tree check: a classified kind must refine `tier0_kind`'s media (image -> sprite ok,
    /// model -> sprite refused).
    pub kind_media: &'a BTreeMap<String, String>,
}

pub fn effective(inputs: &Inputs<'_>) -> Effective {
    let _ = inputs;
    todo!("WP-51")
}
