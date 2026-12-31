//! Loop event delivery; includes transport and path resolution, not loop rules.

use tauri::Emitter;

use crate::filesystem::canonical_loop_event_path;
use crate::loops::delivery::LoopPromptEvents;
use crate::loops::events::{LoopChange, LoopEventPayload, LoopEvents};
use crate::loops::ipc_observer::IpcProbeEvents;
use crate::loops::non_stop_watchdog::{
    NonStopAlarmEvents, NonStopAlarmPayload, NON_STOP_ALARM_EVENT,
};

impl<R: tauri::Runtime> LoopEvents for tauri::AppHandle<R> {
    fn loop_changed(&self, change: LoopChange<'_>) {
        let LoopChange {
            project_path,
            changed_path,
            loop_id,
            kind,
            summary,
            message,
        } = change;
        let project_path = canonical_loop_event_path(project_path);
        let changed_path = canonical_loop_event_path(changed_path);
        let project_path_string = project_path.to_string_lossy().to_string();
        let changed_path_string = changed_path.to_string_lossy().to_string();
        let _ = self.emit(
            "loop_event",
            LoopEventPayload {
                kind: kind.to_string(),
                project_path: project_path_string.clone(),
                loop_id: loop_id.to_string(),
                summary,
                message,
            },
        );
        crate::web::event_broadcast::broadcast_all_r(
            self,
            "ac_project_refresh_requested",
            &serde_json::json!({
                "id": uuid::Uuid::new_v4().to_string(),
                "projectPath": project_path_string,
                "changedPath": changed_path_string,
                "changedName": loop_id,
                "reason": format!("loop{}", capitalize_reason(kind)),
            }),
        );
    }
}

impl<R: tauri::Runtime> LoopPromptEvents for tauri::AppHandle<R> {
    fn last_prompt(&self, session_id: uuid::Uuid, text: &str) {
        emit_last_prompt(session_id, text, |event, payload| {
            crate::web::event_broadcast::broadcast_all_r(self, event, &payload);
            Ok(())
        });
    }
}

fn emit_last_prompt(
    session_id: uuid::Uuid,
    text: &str,
    emit: impl FnOnce(&str, serde_json::Value) -> tauri::Result<()>,
) {
    let _ = emit(
        "last_prompt",
        serde_json::json!({ "sessionId": session_id.to_string(), "text": text }),
    );
}

impl<R: tauri::Runtime> IpcProbeEvents for tauri::AppHandle<R> {
    fn main_silence(&self, now: u64) {
        crate::commands::window::main_window_diagnostics::silence(self, now);
    }

    fn probe(&self, seq: u32, backend_now_ms: u64) {
        let _ = self.emit(
            "ipc_silence_probe",
            serde_json::json!({ "seq": seq, "backendNowMs": backend_now_ms }),
        );
    }
}

impl<R: tauri::Runtime> NonStopAlarmEvents for tauri::AppHandle<R> {
    fn alarm(&self, payload: NonStopAlarmPayload) {
        let _ = self.emit(NON_STOP_ALARM_EVENT, payload);
    }
}

fn capitalize_reason(kind: &str) -> String {
    let mut chars = kind.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => "Changed".to_string(),
    }
}

#[cfg(test)]
mod tests;
