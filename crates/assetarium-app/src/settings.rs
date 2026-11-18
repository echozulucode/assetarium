//! App settings file `<data>/app-settings.json` (machine-local, atomic write). Owner: WP-61.

use std::path::Path;

use crate::dto::Settings;
use crate::AppError;

pub fn load(path: &Path) -> Settings {
    let _ = path;
    todo!("WP-61")
}

/// Merge a JSON patch (camelCase keys of `Settings`; unknown keys refused) and save.
pub fn update(
    path: &Path,
    current: &Settings,
    patch: &serde_json::Value,
) -> Result<Settings, AppError> {
    let _ = (path, current, patch);
    todo!("WP-61")
}
