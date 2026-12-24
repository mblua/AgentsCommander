//! Project groups, registered colors and the instance palette share desktop and web
//! commands. Publish changes only after persistence releases the transaction locks.

use std::path::{Path, PathBuf};

use crate::config::project_settings::{
    canonical_color, load_workgroup_groups, palette_snapshot, registered_color,
    save_project_color_with_palette, save_workgroup_groups, PaletteEdit, WorkgroupGroupsConfig,
};
use crate::config::settings::instance::{instance_settings_target, SettingsFileTarget};
use crate::config::settings::SettingsState;
use crate::web::broadcast::WsBroadcaster;
use crate::web::event_broadcast::{broadcast_all, DesktopBroadcastEvents};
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

type Registry = (Vec<PathBuf>, Vec<PathBuf>, bool);

async fn with_projects<T: Send + 'static>(
    settings: &SettingsState,
    target: Option<SettingsFileTarget>,
    allow_empty_read: bool,
    run: impl FnOnce(&Path, Registry, &[String]) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let settings = settings.clone();
    tokio::task::spawn_blocking(move || {
        let target = target
            .or_else(instance_settings_target)
            .ok_or("Missing settings")?;
        let current = settings
            .blocking_current_read()
            .map_err(|_error| "Settings unavailable")?;
        target.with_registered_projects(&current, allow_empty_read, |dir, projects| {
            run(
                dir,
                (projects.active, projects.archived, projects.complete),
                &current.project_paths,
            )
        })
    })
    .await
    .map_err(|_error| "Project color operation failed")?
}

#[derive(serde::Serialize)]
pub(crate) struct ColorCount {
    color: String,
    count: usize,
}

#[derive(serde::Serialize)]
pub struct ColorPalette {
    colors: Vec<ColorCount>,
    complete: bool,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Action {
    Add,
    Remove,
}

pub(crate) fn palette_updated(
    app: &dyn DesktopBroadcastEvents,
    broadcaster: &WsBroadcaster,
    changed: bool,
) {
    if changed {
        broadcast_all(
            app,
            broadcaster,
            "project_color_palette_updated",
            &json!({}),
        );
    }
}

async fn palette(
    settings: &SettingsState,
    target: Option<SettingsFileTarget>,
    edit: Option<(Action, String)>,
) -> Result<(ColorPalette, bool), String> {
    with_projects(settings, target, edit.is_none(), move |dir, registry, _| {
        let edit = edit.as_ref().map(|(action, value)| match action {
            Action::Add => PaletteEdit::Add(value),
            Action::Remove => PaletteEdit::Remove(value),
        });
        let snapshot = palette_snapshot(dir, || registry, edit)
            .map_err(|_error| "Cannot read or edit project palette")?;
        let colors = snapshot
            .colors
            .into_iter()
            .map(|(color, count)| ColorCount { color, count })
            .collect();
        Ok((
            ColorPalette {
                colors,
                complete: snapshot.complete,
            },
            snapshot.changed,
        ))
    })
    .await
}

pub(crate) async fn get_project_color_palette_inner(
    settings: &SettingsState,
    target: Option<SettingsFileTarget>,
) -> Result<(ColorPalette, bool), String> {
    palette(settings, target, None).await
}

pub(crate) async fn edit_project_color_palette_inner(
    settings: &SettingsState,
    target: Option<SettingsFileTarget>,
    action: Value,
    color: Value,
) -> Result<(ColorPalette, bool), String> {
    if !action.is_string() {
        return Err("Invalid palette action".into());
    }
    let action = serde_json::from_value(action).map_err(|_error| "Invalid palette action")?;
    let color = serde_json::from_value(color).map_err(|_error| "Invalid project color")?;
    palette(settings, target, Some((action, color))).await
}

#[tauri::command]
pub async fn get_project_color_palette(
    app: AppHandle,
    broadcaster: State<'_, WsBroadcaster>,
    settings: State<'_, SettingsState>,
) -> Result<ColorPalette, String> {
    let (result, changed) = get_project_color_palette_inner(&settings, None).await?;
    palette_updated(&app, &broadcaster, changed);
    Ok(result)
}

#[tauri::command]
pub async fn edit_project_color_palette(
    app: AppHandle,
    broadcaster: State<'_, WsBroadcaster>,
    settings: State<'_, SettingsState>,
    action: Value,
    color: Value,
) -> Result<ColorPalette, String> {
    let (result, changed) =
        edit_project_color_palette_inner(&settings, None, action, color).await?;
    palette_updated(&app, &broadcaster, changed);
    Ok(result)
}

fn registered_project<'a>(
    ram: &[String],
    active: &'a [PathBuf],
    path: &str,
) -> Result<&'a Path, String> {
    active
        .iter()
        .find(|p| p.to_str() == Some(path) && ram.iter().any(|v| v == path))
        .map(PathBuf::as_path)
        .ok_or_else(|| "Project is not registered".into())
}

pub(crate) async fn get_project_color_inner(
    settings: &SettingsState,
    path: &str,
    target: Option<SettingsFileTarget>,
) -> Result<(Option<String>, bool), String> {
    let path = path.to_owned();
    with_projects(settings, target, false, move |dir, (active, _, _), ram| {
        let project = registered_project(ram, &active, &path)?;
        registered_color(project, dir).map_err(|_error| "Cannot read project color".into())
    })
    .await
}

#[tauri::command]
pub async fn get_project_color(
    app: AppHandle,
    broadcaster: State<'_, WsBroadcaster>,
    settings: State<'_, SettingsState>,
    path: String,
) -> Result<Option<String>, String> {
    let (result, changed) = get_project_color_inner(&settings, &path, None).await?;
    palette_updated(&app, &broadcaster, changed);
    Ok(result)
}

pub(crate) async fn set_project_color_inner(
    settings: &SettingsState,
    path: &str,
    color: Value,
    target: Option<SettingsFileTarget>,
) -> Result<Option<String>, String> {
    let path = path.to_owned();
    let color = match color {
        Value::Null => None,
        Value::String(value) => Some(canonical_color(&value).ok_or("Invalid project color")?),
        _ => return Err("Invalid project color".into()),
    };
    with_projects(settings, target, false, move |dir, (active, _, _), ram| {
        let project = registered_project(ram, &active, &path)?;
        save_project_color_with_palette(project, color.as_deref(), dir)
            .map_err(|_error| "Cannot save project color")?;
        Ok(color)
    })
    .await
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
    let result = set_project_color_inner(&settings, &path, color, None).await?;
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
