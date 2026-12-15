//! Tauri commands for per-project workgroup groups: `get_project_groups` and
//! `update_project_groups`. An update broadcasts `PROJECT_GROUPS_UPDATED_EVENT` to desktop
//! and web clients. Holds no state; load and save are delegated to
//! `crate::config::project_settings`.

use std::path::Path;

use crate::config::project_settings::{
    load_project_color, load_workgroup_groups, save_project_color, save_workgroup_groups,
    WorkgroupGroupsConfig,
};
use crate::config::settings::SettingsState;
use crate::web::broadcast::WsBroadcaster;
use crate::web::event_broadcast::broadcast_all;
use serde_json::{json, Value};
use tauri::{AppHandle, State};

pub(crate) const PROJECT_GROUPS_UPDATED_EVENT: &str = "project_groups_updated";

pub(crate) fn project_groups_updated_payload(
    project_path: &str,
    config: &WorkgroupGroupsConfig,
) -> Value {
    json!({ "projectPath": project_path, "config": config })
}

pub(crate) fn get_project_groups_inner(path: &str) -> Result<WorkgroupGroupsConfig, String> {
    load_workgroup_groups(Path::new(path))
}

#[tauri::command]
pub async fn get_project_groups(path: String) -> Result<WorkgroupGroupsConfig, String> {
    get_project_groups_inner(&path)
}

pub(crate) fn update_project_groups_inner(
    path: &str,
    config: WorkgroupGroupsConfig,
) -> Result<WorkgroupGroupsConfig, String> {
    save_workgroup_groups(Path::new(path), config)
}

#[tauri::command]
pub async fn update_project_groups(
    app: AppHandle,
    broadcaster: State<'_, WsBroadcaster>,
    path: String,
    config: WorkgroupGroupsConfig,
) -> Result<WorkgroupGroupsConfig, String> {
    let result = update_project_groups_inner(&path, config)?;
    let payload = project_groups_updated_payload(&path, &result);
    broadcast_all(
        &app,
        broadcaster.inner(),
        PROJECT_GROUPS_UPDATED_EVENT,
        &payload,
    );
    Ok(result)
}

pub(crate) const PROJECT_COLOR_UPDATED_EVENT: &str = "project_color_updated";

async fn registered_project(settings: &SettingsState, path: &str) -> Result<String, String> {
    settings
        .read()
        .await
        .project_paths
        .iter()
        .find(|registered| registered.as_str() == path)
        .cloned()
        .ok_or_else(|| "Project is not registered".to_string())
}

pub(crate) async fn get_project_color_inner(
    settings: &SettingsState,
    path: &str,
) -> Result<Option<String>, String> {
    let project = registered_project(settings, path).await?;
    tokio::task::spawn_blocking(move || load_project_color(Path::new(&project)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_project_color(
    settings: State<'_, SettingsState>,
    path: String,
) -> Result<Option<String>, String> {
    get_project_color_inner(&settings, &path).await
}

pub(crate) async fn set_project_color_inner(
    settings: &SettingsState,
    path: &str,
    color: Value,
) -> Result<Option<String>, String> {
    let project = registered_project(settings, path).await?;
    let color = match color {
        Value::Null => None,
        Value::String(value) => Some(value),
        _ => return Err("Invalid project color".into()),
    };
    tokio::task::spawn_blocking(move || {
        save_project_color(Path::new(&project), color.as_deref())?;
        Ok(color)
    })
    .await
    .map_err(|e| e.to_string())?
}

pub(crate) fn project_color_updated_payload(path: &str, color: &Option<String>) -> Value {
    json!({ "projectPath": path, "color": color })
}

#[tauri::command]
pub async fn set_project_color(
    app: AppHandle,
    broadcaster: State<'_, WsBroadcaster>,
    settings: State<'_, SettingsState>,
    path: String,
    color: Value,
) -> Result<Option<String>, String> {
    let result = set_project_color_inner(&settings, &path, color).await?;
    let payload = project_color_updated_payload(&path, &result);
    broadcast_all(
        &app,
        broadcaster.inner(),
        PROJECT_COLOR_UPDATED_EVENT,
        &payload,
    );
    Ok(result)
}

#[cfg(test)]
mod tests;
