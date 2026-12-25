//! Metadata-only discovery. The desktop app detector separately determines
//! whether an installed bundle is eligible for opening or managed profiles.
use super::{antigravity, cursor, grok, ActivitySource};
use tauri::Manager;

#[tauri::command]
pub(crate) async fn activity_sources(app: tauri::AppHandle) -> Result<Vec<ActivitySource>, String> {
    let home = app
        .path()
        .home_dir()
        .map_err(|_| "Home folder unavailable.")?;
    tauri::async_runtime::spawn_blocking(move || {
        [
            (ActivitySource::Antigravity, antigravity::detected(&home)),
            (ActivitySource::Cursor, cursor::detected(&home)),
            (ActivitySource::Grok, grok::detected(&home)),
        ]
        .into_iter()
        .filter_map(|(source, found)| found.then_some(source))
        .collect()
    })
    .await
    .map_err(|_| "Could not check local activity sources.".into())
}
