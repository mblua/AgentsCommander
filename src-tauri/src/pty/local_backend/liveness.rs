//! Child liveness for local sessions. Probes a child through its OS handle (`WaitForSingleObject`
//! on Windows, `try_wait` elsewhere) with panics contained, gates screen-row reads on the child
//! being alive, and reaps a stopped child on a background thread.
//! It owns no state of its own; it works over the backend's `ptys` map and `SessionIoFanout`,
//! and the exit bookkeeping lives in `spawn_diagnostics`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use uuid::Uuid;

use crate::pty::context_scrape::{ContextSessionLiveness, ScreenRowsRead};
use crate::pty::output::SessionIoFanout;
use crate::pty::spawn_diagnostics::{self, ChildLiveness, SpawnRecord, SpawnRegistry};

use super::instance::PtyInstance;

/// The body of `probe_child`, free over the map so the liveness gate can be
/// driven by a test against a real `ConPTY` child.
///
/// The guard is a local and `ChildLiveness` is owned, so the `ptys` lock is released at the
/// return. That is what makes the gate below safe by construction rather than by care: the
/// `match` scrutinee holds no borrow of the map, so no temporary-lifetime extension can
/// carry the guard into an arm and nest `screen_parsers` inside `ptys`.
pub(super) fn probe_child_in(ptys: &Mutex<HashMap<Uuid, PtyInstance>>, id: Uuid) -> ChildLiveness {
    let mut ptys = ptys
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(instance) = ptys.get_mut(&id) else {
        return ChildLiveness::Gone;
    };
    let Some(child) = instance.child.as_mut() else {
        return ChildLiveness::Gone;
    };
    probe_child_contained(child)
}

/// A local session's screen rows, gated on its child actually being alive.
///
/// Why a gate at all: a coding agent's statusline SURVIVES on the frozen grid after the
/// child dies. Verbatim, ~8s after a confirmed `code: 0`, on every exit path that matters -
/// a killed process cannot repaint, and Claude Code never uses the alternate screen, never
/// clears and never restores. PTY EOF never arrives either. Nothing signals the death from
/// any direction, so the frozen grid presents a perfectly well-formed row - glyph present,
/// `%` present, column 2, last match on the grid - that passes every defence the user's
/// pattern has. Liveness is not a regex problem, and asking the child is the only thing
/// that can tell a live 42% from a dead one.
///
/// Free over the map and the fanout, like `resize_instance` above, so the gate can be driven
/// by a test against a real `ConPTY` child: `LocalProcessBackend` itself cannot be built in a
/// unit test (its `GitWatcher` needs a Tauri `AppHandle`), and none of that has anything to
/// do with whether a child is alive.
pub(crate) fn context_liveness_from_child_liveness(
    liveness: &ChildLiveness,
) -> ContextSessionLiveness {
    match liveness {
        ChildLiveness::Alive => ContextSessionLiveness::Live,
        ChildLiveness::Unqueryable(_) => ContextSessionLiveness::Unavailable,
        ChildLiveness::Exited { .. } | ChildLiveness::Gone => ContextSessionLiveness::SessionOver,
    }
}

pub(super) fn screen_rows_if_child_alive(
    ptys: &Mutex<HashMap<Uuid, PtyInstance>>,
    fanout: &SessionIoFanout,
    id: Uuid,
) -> ScreenRowsRead {
    match probe_child_in(ptys, id) {
        ChildLiveness::Alive => match fanout.get_screen_rows(id) {
            Some(rows) => ScreenRowsRead::Rows(rows),
            // The child is alive, so the session is NOT over. A missing or poisoned parser
            // here is a desync or a poisoned lock, never a statement about the session.
            None => ScreenRowsRead::Unavailable,
        },
        ChildLiveness::Exited { .. } | ChildLiveness::Gone => ScreenRowsRead::SessionOver,
        // "We could not ask" is NOT "the child is dead". The oracle is three-valued
        // exactly so those two never merge, and this is the arm that keeps them apart: the
        // same running process reads Alive through a full-rights handle and Unqueryable
        // through one stripped of SYNCHRONIZE. Reporting that as over would deregister a
        // live session permanently, on a child that never died.
        ChildLiveness::Unqueryable(_) => ScreenRowsRead::Unavailable,
    }
}

/// Probe a child while the caller holds the `ptys` guard, and CONTAIN any panic.
///
/// portable-pty locks a mutex of its own inside the child and unwraps it (`try_wait`,
/// `do_kill`, `process_id` and `as_raw_handle` all do). If that mutex is ever poisoned,
/// an unwind from the probe would escape while the `ptys` guard is held and poison the
/// PTY map itself, which every terminal write, resize and kill locks on: a diagnostics
/// probe would silently take the terminal subsystem down with it. Catching AT the call
/// means the guard above us is released normally and the map stays usable.
pub(super) fn probe_child_contained(
    child: &mut Box<dyn portable_pty::Child + Send + Sync>,
) -> ChildLiveness {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| probe_child_liveness(child)))
        .unwrap_or_else(|_| {
            ChildLiveness::Unqueryable("portable-pty child lock is poisoned".to_string())
        })
}

/// Ask Windows directly instead of going through `portable_pty::Child::try_wait`.
/// `WinChild::is_complete` cannot answer honestly: it swallows a failed
/// `GetExitCodeProcess` and returns "not exited" (so a handle whose query rights were
/// stripped by AV/EDR, a known scenario here, reads as ALIVE), and its `STILL_ACTIVE`
/// sentinel is 259, which is also a legal exit code. The process handle is signalled if
/// and only if the child is gone, whatever it exited with, and a handle we cannot wait
/// on fails loudly instead of pretending.
#[cfg(windows)]
pub(super) fn probe_child_liveness(
    child: &mut Box<dyn portable_pty::Child + Send + Sync>,
) -> ChildLiveness {
    use windows_sys::Win32::Foundation::{GetLastError, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};

    let Some(handle) = child.as_raw_handle() else {
        return ChildLiveness::Unqueryable("child exposes no process handle".to_string());
    };

    // SAFETY: `child.as_raw_handle()` supplied a borrowed process handle; the mutable
    // `child` borrow keeps its owner alive. WaitForSingleObject uses a zero timeout.
    match unsafe { WaitForSingleObject(handle.cast(), 0) } {
        WAIT_TIMEOUT => ChildLiveness::Alive,
        WAIT_OBJECT_0 => {
            let mut code: u32 = 0;
            // SAFETY: `handle` remains borrowed from the live `child`; `code` is writable u32
            // storage for GetExitCodeProcess, and its value is used only on success.
            if unsafe { GetExitCodeProcess(handle.cast(), &mut code) } == 0 {
                // SAFETY: GetLastError has no caller preconditions and reads this thread's error
                // immediately after GetExitCodeProcess failed.
                let os_error = unsafe { GetLastError() };
                return ChildLiveness::Unqueryable(format!(
                    "GetExitCodeProcess failed (os error {os_error})"
                ));
            }
            ChildLiveness::Exited {
                code,
                success: code == 0,
            }
        }
        WAIT_FAILED => {
            // SAFETY: GetLastError has no caller preconditions; WAIT_FAILED from the immediately
            // preceding WaitForSingleObject selects this thread's recorded error.
            let os_error = unsafe { GetLastError() };
            ChildLiveness::Unqueryable(format!("WaitForSingleObject failed (os error {os_error})"))
        }
        other => ChildLiveness::Unqueryable(format!("WaitForSingleObject returned {other}")),
    }
}

/// On Unix `try_wait` is `waitpid(WNOHANG)`: it reports a failed poll as `Err`,
/// so it can be trusted to tell "running" from "we could not ask".
#[cfg(not(windows))]
pub(super) fn probe_child_liveness(
    child: &mut Box<dyn portable_pty::Child + Send + Sync>,
) -> ChildLiveness {
    match child.try_wait() {
        Ok(Some(status)) => ChildLiveness::from(&status),
        Ok(None) => ChildLiveness::Alive,
        Err(e) => ChildLiveness::Unqueryable(e.to_string()),
    }
}

pub(super) fn reap_child_in_background(
    session_id: Uuid,
    pid: Option<u32>,
    mut child: Box<dyn portable_pty::Child + Send + Sync>,
    record: Option<Arc<SpawnRecord>>,
) -> std::thread::JoinHandle<Result<(), String>> {
    std::thread::spawn(move || match child.wait() {
        Ok(status) => {
            // The exit AC asked for. The monitor may have reported this child
            // first (it died a hair before our stop); then the event is already on
            // record with the right cause and we only leave a reap crumb.
            let liveness = ChildLiveness::from(&status);
            match record.as_ref() {
                Some(record) => {
                    let cause = record.attribute_exit(record.stop_snapshot());
                    if !record.log_child_exit(cause, &liveness, "reaped-after-stop") {
                        log::debug!(
                            "[pty] Reaped session {session_id} child pid {pid:?}: {status:?} \
                             (exit already reported)"
                        );
                    }
                }
                None => log::info!(
                    "[pty] child-exit session={} pid={:?} cause=ac-requested \
                        detail=reaped-after-stop \
                        child={}",
                    session_id,
                    pid,
                    liveness.as_log()
                ),
            }
            Ok(())
        }
        Err(e) => {
            log::warn!("[pty] Failed to reap session {session_id} child pid {pid:?}: {e}");
            Err(e.to_string())
        }
    })
}

pub(super) fn kill_all_jobs_in(
    ptys: &Mutex<HashMap<Uuid, PtyInstance>>,
    spawn: &SpawnRegistry,
) -> (usize, usize) {
    let mut ptys = ptys
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut terminated = 0;
    let mut jobless = 0;
    for (id, instance) in ptys.iter_mut() {
        // Shutdown stops every live session; tag them all as ours, with the
        // same pre-stop witness every other stop path publishes. Lock order here is
        // ptys -> diagnostics registry; nothing ever takes them the other way round
        // (the monitor holds no registry lock while it probes under ptys).
        let child_at_stop = match instance.child.as_mut() {
            Some(child) => probe_child_contained(child),
            None => ChildLiveness::Gone,
        };
        spawn_diagnostics::mark_ac_stop(*id, "app-shutdown", Some(child_at_stop), spawn);
        match instance.job.as_ref() {
            Some(job) => {
                job.terminate();
                terminated += 1;
                log::info!("[pty] terminated job object for session {id} at shutdown");
            }
            None => jobless += 1,
        }
    }
    (terminated, jobless)
}

#[cfg(target_os = "linux")]
use crate::{
    filesystem::processes as procfs,
    pty::response_close::{helper_pattern, Blocker, DetachedWork, ServiceScope, WorkQuery},
};
#[cfg(target_os = "linux")]
use std::{collections::HashSet, env::VarError};
#[cfg(target_os = "linux")]
pub(super) struct ApprovedService {
    path: String,
    id: procfs::FileId,
}
#[cfg(target_os = "linux")]
#[derive(Default)]
pub(super) struct ServiceRules {
    pub(super) allowed: Vec<ApprovedService>,
    denied: HashSet<String>,
}

/// Which direct children `scan_tree` may ignore once its structural checks pass.
#[cfg(target_os = "linux")]
#[derive(Default)]
pub(super) struct Approvals {
    pub(super) services: ServiceRules,
    pub(super) helpers: Vec<regex::Regex>,
}

#[cfg(target_os = "linux")]
impl Approvals {
    pub(super) fn allows(&self, path: &std::path::Path, id: procfs::FileId) -> bool {
        let Some(exe) = path.to_str() else {
            return false;
        };
        let service = || {
            self.services
                .allowed
                .iter()
                .any(|rule| rule.id == id && rule.path == exe)
        };
        let helper = || {
            !self.services.denied.contains(exe)
                && path
                    .file_name()
                    .and_then(std::ffi::OsStr::to_str)
                    .is_some_and(|name| self.helpers.iter().any(|helper| helper.is_match(name)))
        };
        (service() || helper()) && procfs::executable(path) == Some(id)
    }
}

#[cfg(target_os = "linux")]
fn selector<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    serde::Deserialize::deserialize(d).map(Some)
}
#[cfg(target_os = "linux")]
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Rule {
    project: String,
    #[serde(default, deserialize_with = "selector")]
    team: Option<String>,
    #[serde(default, deserialize_with = "selector")]
    agent: Option<String>,
    #[serde(default, deserialize_with = "selector")]
    coding_agent: Option<String>,
    exe: String,
    service: String,
    effect: String,
}

#[cfg(target_os = "linux")]
fn service_rules(raw: &str, scope: &ServiceScope) -> Option<ServiceRules> {
    if raw.len() > 65536 {
        return None;
    }
    let rules = serde_json::from_str::<Vec<Rule>>(raw).ok()?;
    if rules.len() > 128 {
        return None;
    }
    let mut permits = HashMap::new();
    for r in rules {
        let path = std::path::Path::new(&r.exe);
        if [
            Some(&r.project),
            Some(&r.exe),
            r.team.as_ref(),
            r.agent.as_ref(),
            r.coding_agent.as_ref(),
        ]
        .into_iter()
        .flatten()
        .any(|v| v.trim().is_empty() || v.contains(['*', '?', '[', ']']))
            || !procfs::canonical(&r.project)
            || !procfs::canonical(&r.exe)
            || r.agent.as_ref().is_some_and(|p| !procfs::canonical(p))
            || !matches!(r.effect.as_str(), "allow" | "deny")
            || procfs::catalog(&r.service).is_none()
            || path.file_name().and_then(std::ffi::OsStr::to_str) != Some(&r.service)
        {
            return None;
        }
        if r.project == scope.project
            && r.team.as_ref().is_none_or(|v| *v == scope.team)
            && r.agent.as_ref().is_none_or(|v| *v == scope.agent)
            && r.coding_agent
                .as_ref()
                .is_none_or(|v| *v == scope.coding_agent)
        {
            let permit = permits.entry(r.exe).or_insert(true);
            *permit &= r.effect == "allow";
        }
    }
    let mut result = ServiceRules::default();
    for (path, permit) in permits {
        if !permit {
            result.denied.insert(path);
        } else if let Some(id) = procfs::executable(std::path::Path::new(&path)) {
            result.allowed.push(ApprovedService { path, id });
        }
    }
    Some(result)
}

/// A set but invalid variable approves nothing and also turns the helper patterns off.
#[cfg(target_os = "linux")]
pub(super) fn approvals(
    variable: Result<String, VarError>,
    scope: Option<&ServiceScope>,
) -> Approvals {
    let Some(scope) = scope else {
        return Approvals::default();
    };
    let services = match variable {
        Ok(raw) if !raw.trim().is_empty() => service_rules(&raw, scope),
        Ok(_) | Err(VarError::NotPresent) => Some(ServiceRules::default()),
        Err(VarError::NotUnicode(_)) => None,
    };
    let Some(services) = services else {
        return Approvals::default();
    };
    Approvals {
        services,
        helpers: scope
            .helper_patterns
            .iter()
            .filter_map(|pattern| helper_pattern::compile(pattern).ok())
            .collect(),
    }
}

#[cfg(target_os = "linux")]
pub(super) fn detached_work_for_pid(
    pid: Option<u32>,
    sender: Option<&procfs::SenderMatch>,
    approvals: &Approvals,
) -> DetachedWork {
    let Some(pid) = pid else {
        return DetachedWork::Unknown {
            reason: "pid_missing",
        };
    };
    let scan = procfs::scan_settled(
        pid,
        &|| procfs::held_fifos(pid),
        procfs::PROC_TREE_LIMIT,
        &|node| {
            node.exe
                .as_ref()
                .is_some_and(|(path, id)| approvals.allows(path, *id))
        },
        &procfs::root_peer(pid),
        &mut |p| procfs::read_node(p, sender),
    );
    if !scan.root_present {
        return DetachedWork::Clear;
    }
    if let Some((pid, start, label)) = scan.first {
        DetachedWork::Busy {
            count: scan.work,
            first: Blocker {
                pid,
                start,
                label: label.unwrap_or("proceso desconocido"),
            },
        }
    } else if let Some(reason) = scan.uncertain {
        DetachedWork::Unknown { reason }
    } else {
        DetachedWork::Clear
    }
}

#[cfg(target_os = "linux")]
pub(super) fn detached_work_in(
    ptys: &Mutex<HashMap<Uuid, PtyInstance>>,
    id: Uuid,
    query: Option<&WorkQuery>,
) -> Option<DetachedWork> {
    let work = match procfs::proc_children_supported() {
        Ok(false) => return None,
        Err(_) => DetachedWork::Unknown {
            reason: "proc_access",
        },
        Ok(true) => {
            let pid = {
                let guard = ptys
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let Some(child) = guard.get(&id).and_then(|i| i.child.as_ref()) else {
                    return Some(DetachedWork::Clear);
                };
                child.process_id()
            };
            let sender = query.and_then(|q| {
                procfs::sender_match_for(
                    std::path::Path::new("/proc/self/exe"),
                    q.token.to_string(),
                    q.to.clone(),
                )
            });
            let approvals = approvals(
                crate::config::environment::response_close_services(),
                query.and_then(|q| q.scope.as_ref()),
            );
            detached_work_for_pid(pid, sender.as_ref(), &approvals)
        }
    };
    match work {
        DetachedWork::Busy { count, .. } => {
            log::debug!(
                target: "agentscommander_lib::response_close_diag",
                "response_close_diag stage=work_probe outcome=busy id={id} count={count}"
            );
        }
        DetachedWork::Unknown { reason } => {
            log::debug!(
                target: "agentscommander_lib::response_close_diag",
                "response_close_diag stage=work_probe outcome=unknown id={id} reason={reason}"
            );
        }
        DetachedWork::Clear => {}
    }
    Some(work)
}
