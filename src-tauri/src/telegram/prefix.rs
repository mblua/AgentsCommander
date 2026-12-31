//! Pure outbound prefix formatting for Telegram bridge messages.
//! Resolves session identity and live `CTX` percentage from path and metadata;
//! performs no Tauri calls, disk I/O, or locking.

use std::path::Path;

use crate::config::ac_root::find_ac_root_segment;
use crate::config::entity_prefix::entity_prefix_of;
use crate::config::temp_rooms::is_temp_room_path_in;
use crate::path_utils::{normalize_windows_verbatim_path, normalize_windows_verbatim_path_buf};

pub(crate) struct OutboundPrefixInput<'a> {
    pub(crate) name: &'a str,
    pub(crate) working_directory: &'a str,
    pub(crate) is_root_agent: bool,
    pub(crate) context_percent: Option<u8>,
}

pub(crate) fn format_outbound_prefix(input: &OutboundPrefixInput<'_>) -> String {
    let config_dir = crate::config::config_dir();
    format_outbound_prefix_with_config_dir(input, config_dir.as_deref())
}

pub(crate) fn format_outbound_prefix_with_config_dir(
    input: &OutboundPrefixInput<'_>,
    config_dir: Option<&Path>,
) -> String {
    let ctx = ctx_token(input.context_percent);
    if input.is_root_agent {
        return format!("Root Agent - {ctx}: ");
    }

    if let Some(temp_room) =
        config_dir.and_then(|base| temp_room_short_id(input.working_directory, base))
    {
        return format!("{temp_room} - {ctx}: ");
    }

    let (project, room) = ac_project_and_room(input.working_directory);
    if let (Some(project), Some(room)) = (project.as_deref(), room.as_deref()) {
        return format!("{project} - {room} - {ctx}: ");
    }

    let name = sanitize_label_part(input.name);
    if let Some(project) = project {
        return if name.is_empty() {
            format!("{project} - {ctx}: ")
        } else {
            format!("{project} - {name} - {ctx}: ")
        };
    }

    if name.is_empty() {
        format!("{ctx}: ")
    } else {
        format!("{name} - {ctx}: ")
    }
}

fn ctx_token(pct: Option<u8>) -> String {
    pct.map_or_else(|| "CTX --%".to_owned(), |n| format!("CTX {n}%"))
}

fn sanitize_label_part(raw: &str) -> String {
    raw.replace(['\r', '\n', '\t'], " ").trim().to_owned()
}

fn is_windows_drive_segment(seg: &str) -> bool {
    seg.len() == 2 && seg.as_bytes()[0].is_ascii_alphabetic() && seg.as_bytes()[1] == b':'
}

fn temp_room_short_id(cwd: &str, base: &Path) -> Option<String> {
    let norm_cwd = normalize_windows_verbatim_path(cwd);
    let norm_base = normalize_windows_verbatim_path_buf(base);
    if !is_temp_room_path_in(&norm_cwd, &norm_base) {
        return None;
    }
    Path::new(&norm_cwd)
        .file_name()?
        .to_str()?
        .strip_prefix("temp-room-")
        .map(str::to_owned)
}

fn short_room_segment(seg: &str) -> Option<String> {
    let prefix = entity_prefix_of(seg)?;
    let rest = &seg[prefix.len()..];
    if let Some((digits, team)) = rest.split_once('-') {
        if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) && !team.is_empty() {
            return Some(format!("{prefix}{digits}"));
        }
        return None;
    }
    if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
        return Some(format!("{prefix}{rest}"));
    }
    None
}

fn ac_project_and_room(cwd: &str) -> (Option<String>, Option<String>) {
    let normalized = cwd.replace('\\', "/");
    let parts: Vec<&str> = normalized.split('/').filter(|s| !s.is_empty()).collect();
    let Some(ac_idx) = find_ac_root_segment(&parts) else {
        return (None, None);
    };
    if ac_idx == 0 {
        return (None, None);
    }
    let parent = parts[ac_idx - 1];
    if matches!(parent, "." | "..") || is_windows_drive_segment(parent) {
        return (None, None);
    }
    let project = sanitize_label_part(parent);
    if project.is_empty() {
        return (None, None);
    }
    let room = parts.get(ac_idx + 1).copied().and_then(short_room_segment);
    (Some(project), room)
}

#[cfg(test)]
mod tests;
