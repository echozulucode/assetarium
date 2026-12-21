//! Lenient MCP parameters (contract v5 §19.27.6, Iconarium `048575e`). Models often send one
//! value where a list is expected (`"packs": "kaykit"`) or a number where a string reference is
//! expected. Both are accepted; the advertised schemas stay as declared on the fields.

use serde::{Deserialize, Deserializer};

#[derive(Deserialize)]
#[serde(untagged)]
enum StrOrNum {
    Str(String),
    Int(i64),
    Num(f64),
}

impl From<StrOrNum> for String {
    fn from(v: StrOrNum) -> String {
        match v {
            StrOrNum::Str(s) => s,
            StrOrNum::Int(i) => i.to_string(),
            StrOrNum::Num(n) => n.to_string(),
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMany {
    Many(Vec<StrOrNum>),
    One(StrOrNum),
}

/// A list of strings; a single string or number is a one-element list; `null` is empty.
pub fn list<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(match Option::<OneOrMany>::deserialize(d)? {
        None => Vec::new(),
        Some(OneOrMany::One(v)) => vec![v.into()],
        Some(OneOrMany::Many(v)) => v.into_iter().map(String::from).collect(),
    })
}

/// An optional string reference that may arrive as a number.
pub fn opt_ref<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(Option::<StrOrNum>::deserialize(d)?.map(String::from))
}

/// A required string reference that may arrive as a number.
pub fn req_ref<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(StrOrNum::deserialize(d)?.into())
}

#[cfg(test)]
mod tests {
    use super::super::preview_tools::PreviewParams;
    use super::super::read_tools::{ListFoldersParams, ListKitsParams, SearchParams};

    #[test]
    fn single_values_and_numbers_are_accepted() {
        let p: SearchParams =
            serde_json::from_value(serde_json::json!({"packs": "kaykit"})).unwrap();
        assert_eq!(p.packs, ["kaykit"]);
        let p: SearchParams = serde_json::from_value(
            serde_json::json!({"packs": ["a", "b"], "tags": 7, "kinds": null}),
        )
        .unwrap();
        assert_eq!(p.packs, ["a", "b"]);
        assert_eq!(p.tags, ["7"]);
        assert!(p.kinds.is_empty());
        let p: SearchParams = serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(p.packs.is_empty());
        let p: ListKitsParams = serde_json::from_value(serde_json::json!({"pack": 3})).unwrap();
        assert_eq!(p.pack.as_deref(), Some("3"));
        let p: ListFoldersParams =
            serde_json::from_value(serde_json::json!({"pack": "kenney-3d"})).unwrap();
        assert_eq!(p.pack, "kenney-3d");
        let p: PreviewParams =
            serde_json::from_value(serde_json::json!({"ids": "ast_00000000"})).unwrap();
        assert_eq!(p.ids, ["ast_00000000"]);
        // The advertised schema keeps the declared types.
        let schema = serde_json::to_value(schemars::schema_for!(SearchParams)).unwrap();
        assert_eq!(
            schema["properties"]["packs"]["type"],
            serde_json::json!("array")
        );
    }
}
