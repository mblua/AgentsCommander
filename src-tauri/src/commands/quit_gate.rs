//! Tauri commands for the coordinated app quit: `quit_gate_register`, `quit_gate_unregister`,
//! `quit_gate_resolve`, `quit_gate_progress` and `quit_application`.
//! Thin wrappers that pass the window label to the managed `QuitGate`; gate state and quit
//! logic live in `crate::quit_gate`.

use std::sync::Arc;

use crate::quit_gate::{
    apply_quit_gate_effects, quit_gate_run, safe_attempt, valid_quit_id, QuitGate, QuitGateHost,
    QuitGateRegistration, QuitOutcome, QuitOutcomeKind, TauriQuitHost, QUIT_GATE_MAIN_LABEL,
};

#[tauri::command]
pub(crate) fn quit_gate_register(
    window: tauri::WebviewWindow,
    gate: tauri::State<'_, Arc<QuitGate>>,
) -> QuitGateRegistration {
    gate.register(window.label())
}

#[tauri::command]
pub(crate) fn quit_gate_unregister(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    gate: tauri::State<'_, Arc<QuitGate>>,
) {
    let effects = gate.unregister(window.label());
    apply_quit_gate_effects(&TauriQuitHost::new(app), &effects);
}

#[tauri::command]
pub(crate) fn quit_gate_resolve(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    gate: tauri::State<'_, Arc<QuitGate>>,
    epoch: u64,
    consent: bool,
) {
    let effects = gate.resolve(window.label(), epoch, consent);
    apply_quit_gate_effects(&TauriQuitHost::new(app), &effects);
}

#[tauri::command]
pub(crate) fn quit_gate_progress(
    window: tauri::WebviewWindow,
    gate: tauri::State<'_, Arc<QuitGate>>,
    epoch: u64,
    busy: bool,
) {
    gate.progress(window.label(), epoch, busy);
}

#[tauri::command]
pub(crate) async fn quit_application(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    gate: tauri::State<'_, Arc<QuitGate>>,
    force: bool,
    epoch: Option<u64>,
    attempt_id: Option<String>,
) -> Result<QuitOutcome, String> {
    let gate = Arc::clone(gate.inner());
    let host: Arc<dyn QuitGateHost> = Arc::new(TauriQuitHost::new(app));
    let label = window.label().to_string();
    let caller = if label == QUIT_GATE_MAIN_LABEL {
        "main"
    } else {
        "other"
    };
    let pid = std::process::id();
    let attempt = attempt_id.as_deref().map(safe_attempt).unwrap_or("none");
    log::info!(
        "[main-close] pid={pid} source=ipc stage=receipt caller={caller} force={force} \
         epoch={epoch:?} attempt={attempt}"
    );
    let result = quit_gate_run(gate, host, &label, force, epoch, attempt_id).await;
    match &result {
        Ok(value) => log::info!(
            "[main-close] pid={pid} source=ipc stage=result epoch={} outcome={:?}",
            value.epoch,
            value.outcome
        ),
        Err(_) => {
            let category = if caller == "main" {
                "attempt"
            } else {
                "caller"
            };
            log::info!("[main-close] pid={pid} source=ipc stage=rejection category={category}");
        }
    }
    result
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
enum CloseStage {
    RequestedPrevented,
    Ignored,
    CountStart,
    CountOk,
    CountError,
    Modal,
    Cancel,
    Confirm,
    RoundStart,
    Placement,
    Listening,
    ListenerError,
    Invoke,
    Result,
    Rejection,
    Started,
    Cancelled,
    Aborted,
    Stale,
    Exiting,
    Force,
    Retry,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CloseRecord {
    close_id: String,
    stage: CloseStage,
    attempt_id: Option<String>,
    epoch: Option<u64>,
    count: Option<u32>,
    outcome: Option<QuitOutcomeKind>,
}

#[tauri::command]
pub(crate) fn append_quit_diagnostic<R: tauri::Runtime>(
    window: tauri::WebviewWindow<R>,
    record: serde_json::Value,
) -> Result<(), String> {
    if window.label() != QUIT_GATE_MAIN_LABEL {
        return Err("main window required".into());
    }
    const INVALID: &str = "invalid quit diagnostic";
    let fields = record.as_object().ok_or(INVALID)?;
    if fields.values().any(|v| !v.is_string() && !v.is_number()) {
        return Err(INVALID.into());
    }
    let Ok(r) = serde_json::from_value::<CloseRecord>(record) else {
        return Err(INVALID.into());
    };
    if !valid_quit_id(&r.close_id)
        || r.attempt_id.as_deref().is_some_and(|id| !valid_quit_id(id))
        || r.epoch.is_some_and(|n| n > 9_007_199_254_740_991)
    {
        return Err(INVALID.into());
    }
    log::info!(
        "[main-close] pid={} source=ui closeId={} stage={:?} attemptId={:?} \
         epoch={:?} count={:?} outcome={:?}",
        std::process::id(),
        r.close_id,
        r.stage,
        r.attempt_id,
        r.epoch,
        r.count,
        r.outcome
    );
    Ok(())
}
