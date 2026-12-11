//! The Skills tab's questions to this computer's daemon. The daemon checks every name and path.

use maitty_shared::extensions::{ExtRequest, ExtTarget};

#[tauri::command]
pub async fn skills(request: ExtRequest) -> Result<serde_json::Value, String> {
    maitty_desktop_client::skills(request).await.map_err(|error| format!("{error:#}"))
}

#[tauri::command]
pub async fn skill_file(target: ExtTarget) -> Result<serde_json::Value, String> {
    maitty_desktop_client::skill_file(target).await.map_err(|error| format!("{error:#}"))
}
