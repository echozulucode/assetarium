//! Effective labels per asset (§12.2, §19.4.5): `tags.yaml` > accepted LLM > rules (higher `conf`,
//! then rule precedence) > publisher > fact. Called by the index build. Owner: WP-51.

use std::collections::BTreeMap;

use super::overlay::Override;
use super::Label;

/// Facets the analysers measure (`facts::merge_asset_facts`): only an override replaces them.
pub const MEASURED_FACETS: [&str; 3] = ["rigged", "animated", "tile_size"];

/// Tag row that marks an asset whose effective category is provisional (folder-role-only rules
/// label, or an LLM label before `audit accept`).
pub const PROVISIONAL_TAG: &str = "provisional";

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

/// Pool choice between the rules label and an un-accepted LLM label: higher `conf`, rules on a tie.
fn pick_pool<'a>(rules: Option<&'a Label>, llm: Option<&'a Label>) -> Option<(&'a Label, Source)> {
    match (rules, llm) {
        (Some(r), Some(l)) => Some(if l.conf > r.conf {
            (l, "llm")
        } else {
            (r, "rules")
        }),
        (Some(r), None) => Some((r, "rules")),
        (None, Some(l)) => Some((l, "llm")),
        (None, None) => None,
    }
}

pub fn effective(inputs: &Inputs<'_>) -> Effective {
    let ov = inputs.overlay;
    let acc: Option<&Label> = inputs.llm.filter(|_| inputs.llm_accepted);
    let pool_llm: Option<&Label> = inputs.llm.filter(|_| !inputs.llm_accepted);
    let media = inputs.kind_media.get(inputs.tier0_kind);
    let in_media = |k: &str| {
        k == inputs.tier0_kind
            || matches!((media, inputs.kind_media.get(k)), (Some(a), Some(b)) if a == b)
    };

    // kind: override > accepted LLM > rules / un-accepted LLM > Tier 0; never across media.
    let mut kind = inputs.tier0_kind.to_owned();
    let cands = [
        ov.and_then(|o| o.kind.as_deref()),
        acc.and_then(|l| l.kind.as_deref()),
        pick_kind(inputs.rules, pool_llm),
    ];
    if let Some(k) = cands.into_iter().flatten().find(|k| in_media(k)) {
        kind = k.to_owned();
    }

    // category
    let (category, conf, provisional, cat_source) =
        if let Some(c) = ov.and_then(|o| o.category.clone()) {
            (Some(c), 1.0, false, "override")
        } else if let Some(l) = acc.filter(|l| l.category.is_some()) {
            (l.category.clone(), l.conf, false, "llm")
        } else {
            let r = inputs.rules.filter(|l| l.category.is_some());
            let l = pool_llm.filter(|l| l.category.is_some());
            match pick_pool(r, l) {
                Some((lab, "llm")) => (lab.category.clone(), lab.conf, true, "llm"),
                Some((lab, _)) => (lab.category.clone(), lab.conf, lab.provisional, "rules"),
                None => (None, 0.0, false, "rules"),
            }
        };

    // facets: per name, override > accepted LLM > rules / un-accepted LLM > fact
    let mut names: BTreeMap<String, ()> = BTreeMap::new();
    for (n, _) in inputs.fact_facets {
        names.insert(n.clone(), ());
    }
    for l in [inputs.rules, inputs.llm].into_iter().flatten() {
        for n in l.facets.keys() {
            names.insert(n.clone(), ());
        }
    }
    if let Some(o) = ov {
        for n in o.facets.keys() {
            names.insert(n.clone(), ());
        }
    }
    let mut facets = Vec::new();
    for n in names.keys() {
        let from_pool = |l: &Label| l.facets.contains_key(n);
        let pooled = pick_pool(
            inputs.rules.filter(|l| from_pool(l)),
            pool_llm.filter(|l| from_pool(l)),
        );
        // A measured fact (`rigged`, `animated`, `tile_size`) is replaced by an override only: a
        // rules or model label never overwrites it (WP-55 M1).
        let measured =
            MEASURED_FACETS.contains(&n.as_str()) && inputs.fact_facets.iter().any(|(k, _)| k == n);
        let got: Option<(String, Source)> = if let Some(v) = ov.and_then(|o| o.facets.get(n)) {
            Some((v.clone(), "override"))
        } else if measured {
            inputs
                .fact_facets
                .iter()
                .find(|(k, _)| k == n)
                .map(|(_, v)| (v.clone(), "fact"))
        } else if let Some(v) = acc.and_then(|l| l.facets.get(n)) {
            Some((v.clone(), "llm"))
        } else if let Some((l, src)) = pooled {
            l.facets.get(n).map(|v| (v.clone(), src))
        } else {
            inputs
                .fact_facets
                .iter()
                .find(|(k, _)| k == n)
                .map(|(_, v)| (v.clone(), "fact"))
        };
        if let Some((v, src)) = got {
            facets.push((n.clone(), v, src));
        }
    }

    // tags: union of sources minus override removals (an explicit override add stays)
    let removed: Vec<&String> = ov
        .map(|o| o.tags.remove.iter().collect())
        .unwrap_or_default();
    let mut tags: Vec<(String, Source, Option<f32>, bool)> = Vec::new();
    if let Some(l) = inputs.rules {
        for t in &l.tags {
            tags.push((t.clone(), "rules", Some(l.conf), l.provisional));
        }
    }
    if let Some(l) = inputs.llm {
        for t in &l.tags {
            tags.push((t.clone(), "llm", Some(l.conf), !inputs.llm_accepted));
        }
    }
    // A provisional category is visible to search as the tag `provisional`, with the source and
    // confidence of the label that supplied the category (no schema change, WP-55 M5).
    if provisional && category.is_some() {
        tags.push((PROVISIONAL_TAG.to_owned(), cat_source, Some(conf), true));
    }
    tags.retain(|(t, ..)| !removed.contains(&t));
    if let Some(o) = ov {
        for t in &o.tags.add {
            tags.push((t.clone(), "override", None, false));
        }
    }
    tags.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
    tags.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);

    Effective {
        kind,
        category,
        facets,
        tags,
        provisional,
        conf,
    }
}

fn pick_kind<'a>(rules: Option<&'a Label>, llm: Option<&'a Label>) -> Option<&'a str> {
    pick_pool(
        rules.filter(|l| l.kind.is_some()),
        llm.filter(|l| l.kind.is_some()),
    )
    .and_then(|(l, _)| l.kind.as_deref())
}
