//! App settings file `<data>/app-settings.json` (machine-local, atomic write). Owner: WP-61.

use std::path::Path;

use crate::dto::Settings;
use crate::AppError;

/// The file is tiny; anything larger is not ours and is ignored.
const MAX_SETTINGS_BYTES: u64 = 64 * 1024;

const BACKGROUNDS: [&str; 3] = ["checker", "white", "dark"];
const FORMATS: [&str; 4] = ["gltf", "glb", "fbx", "obj"];

/// Defaults overlaid with the file's known keys. A missing, oversized or malformed file, or a
/// value out of range, falls back to the default for that value (never an error: the app must
/// start).
pub fn load(path: &Path) -> Settings {
    let base = Settings::default();
    let text = match std::fs::metadata(path) {
        Ok(m) if m.len() <= MAX_SETTINGS_BYTES => std::fs::read_to_string(path).ok(),
        _ => None,
    };
    let Some(text) = text else { return base };
    let Ok(serde_json::Value::Object(file)) = serde_json::from_str::<serde_json::Value>(&text)
    else {
        tracing::warn!("{} is not a JSON object; using defaults", path.display());
        return base;
    };
    let mut out = base;
    for (k, v) in file {
        // Value by value, so one bad entry does not reset the others.
        let mut one = serde_json::Map::new();
        one.insert(k, v);
        if let Ok(next) = merged(&out, &serde_json::Value::Object(one)) {
            if validate(&next).is_ok() {
                out = next;
            }
        }
    }
    out
}

/// Merge a JSON patch (camelCase keys of `Settings`; unknown keys refused) and save.
pub fn update(
    path: &Path,
    current: &Settings,
    patch: &serde_json::Value,
) -> Result<Settings, AppError> {
    let next = merged(current, patch)?;
    validate(&next)?;
    save(path, &next)?;
    Ok(next)
}

fn merged(current: &Settings, patch: &serde_json::Value) -> Result<Settings, AppError> {
    let serde_json::Value::Object(p) = patch else {
        return Err(AppError::new(
            "invalid",
            "settings patch must be a JSON object",
        ));
    };
    let mut value =
        serde_json::to_value(current).map_err(|e| AppError::new("error", e.to_string()))?;
    let serde_json::Value::Object(base) = &mut value else {
        return Err(AppError::new(
            "error",
            "settings did not serialize to an object",
        ));
    };
    for (k, v) in p {
        if !base.contains_key(k) {
            return Err(AppError::new(
                "invalid",
                format!("unknown setting `{}`", cut(k)),
            ));
        }
        base.insert(k.clone(), v.clone());
    }
    serde_json::from_value(value)
        .map_err(|e| AppError::new("invalid", format!("invalid settings: {e}")))
}

fn validate(s: &Settings) -> Result<(), AppError> {
    if !(96..=256).contains(&s.cell_size) {
        return Err(AppError::new("invalid", "cellSize must be 96..=256"));
    }
    if !BACKGROUNDS.contains(&s.background.as_str()) {
        return Err(AppError::new(
            "invalid",
            "background must be checker, white or dark",
        ));
    }
    if !FORMATS.contains(&s.preferred_format.as_str()) {
        return Err(AppError::new(
            "invalid",
            "preferredFormat must be gltf, glb, fbx or obj",
        ));
    }
    Ok(())
}

/// Unique temp file in the same folder, then rename (a reader sees the old or the new file).
pub(crate) fn save(path: &Path, s: &Settings) -> Result<(), AppError> {
    let text =
        serde_json::to_string_pretty(s).map_err(|e| AppError::new("error", e.to_string()))?;
    atomic_write(path, text.as_bytes())
}

pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), AppError> {
    let io = |e: std::io::Error| AppError::new("io", format!("{}: {e}", path.display()));
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(io)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "settings".into());
    let tmp = dir.join(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let result = (|| {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        rename_retry(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.map_err(io)
}

static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Windows: a rename onto a file held open by a scanner fails with a sharing violation for a
/// moment; retry like the catalog writers (§4.0).
fn rename_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut last = None;
    for _ in 0..10 {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                last = Some(e);
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("rename failed")))
}

fn cut(s: &str) -> String {
    s.chars().take(64).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn update_merges_validates_and_saves() {
        let td = tempfile::tempdir().unwrap();
        let f = td.path().join("sub/app-settings.json");
        let s = Settings::default();
        let next = update(&f, &s, &json!({"cellSize": 200, "background": "dark"})).unwrap();
        assert_eq!(next.cell_size, 200);
        assert_eq!(next.background, "dark");
        assert_eq!(load(&f), next);
        for bad in [
            json!({"nope": 1}),
            json!({"cellSize": 10}),
            json!({"cellSize": "big"}),
            json!({"background": "pink"}),
            json!({"preferredFormat": "blend"}),
            json!([1]),
        ] {
            assert_eq!(
                update(&f, &next, &bad).unwrap_err().kind,
                "invalid",
                "{bad}"
            );
        }
        assert_eq!(load(&f), next, "a refused patch does not touch the file");
    }

    #[test]
    fn load_is_lenient() {
        let td = tempfile::tempdir().unwrap();
        let f = td.path().join("s.json");
        assert_eq!(load(&f), Settings::default());
        std::fs::write(&f, "not json").unwrap();
        assert_eq!(load(&f), Settings::default());
        std::fs::write(&f, r#"{"cellSize": 5000, "viewerGrid": false, "extra": 1}"#).unwrap();
        let s = load(&f);
        assert_eq!(s.cell_size, 160, "out of range keeps the default");
        assert!(!s.viewer_grid);
    }
}
