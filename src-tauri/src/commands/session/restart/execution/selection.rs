//! Restart agent selection: which agent and spawn recipe a restart launches.
//! `resolve_restart_selection` uses `matched_selection` and the configured spawn resolver, and
//! pairs it with the default host shell. Pure over `AppSettings`; owns no state.

use crate::commands::session::agent_command::{matched_selection, MatchedSelection};
use crate::commands::session::create::launch::resolve_configured_agent_spawn_for_cwd;
use crate::config::agent_command::AgentSpawnCommand;
use crate::config::agent_config::read_agent_local_config;
use crate::config::agent_local_dir_name;
use crate::config::coding_agent_profiles::read_replica_current_coding_agent;
use crate::config::session_context::is_replica_agent_dir;
use crate::config::settings::AppSettings;
use crate::pty::backend::ResolvedAgentHostShell;
use std::path::Path;

pub(crate) struct RestartSelection {
    pub(crate) selected_agent_id: Option<String>,
    pub(crate) resolved_spawn: Option<AgentSpawnCommand>,
    pub(crate) resolved_agent_host_shell: Option<ResolvedAgentHostShell>,
}

/// D13–D14 (#5912 AC2): in Scope S (UI restart of a replica whose
/// `tooling.currentCodingAgent` is non-empty and no longer configured),
/// read wake's per-instance `lastCodingAgent` if it names a configured agent.
fn wake_last_agent(cfg: &AppSettings, cwd: &str) -> Option<String> {
    if !is_replica_agent_dir(cwd) {
        return None;
    }
    let current = read_replica_current_coding_agent(Path::new(cwd))?;
    let current = current.trim();
    if current.is_empty() || cfg.agents.iter().any(|agent| agent.id == current) {
        return None;
    }
    let local_dir = Path::new(cwd).join(agent_local_dir_name());
    let last = read_agent_local_config(&local_dir).and_then(|c| c.tooling.last_coding_agent)?;
    if !cfg.agents.iter().any(|agent| agent.id == last) {
        return None;
    }
    log::warn!(
        "[restart] currentCodingAgent '{current}' in '{cwd}' is not configured; \
         restarting with lastCodingAgent '{last}' (wake rule)"
    );
    Some(last)
}

pub(crate) fn resolve_restart_selection(
    cfg: &AppSettings,
    cwd: &str,
    requested_agent_id: Option<&str>,
    stored_agent_id: Option<&str>,
    selected_requested_profile: Option<&str>,
    wake_fallback: bool,
) -> Result<RestartSelection, String> {
    let fallback_last =
        if wake_fallback && requested_agent_id.is_none() && stored_agent_id.is_some() {
            wake_last_agent(cfg, cwd)
        } else {
            None
        };
    let selection = matched_selection(
        cfg,
        cwd,
        fallback_last.as_deref().or(requested_agent_id),
        stored_agent_id,
        selected_requested_profile,
    );
    let (selected_agent_id, resolved_spawn) = match selection {
        MatchedSelection::NoAgent => (None, None),
        MatchedSelection::Unresolved { reference } => {
            return Err(format!(
                "unresolved_coding_agent_reference: '{reference}' matches \
                 no configured coding agent"
            ));
        }
        MatchedSelection::Agent {
            agent_id,
            profile_letter,
            authoritative,
            tier,
            original_letter,
        } => {
            let spawn = resolve_configured_agent_spawn_for_cwd(
                cfg,
                &agent_id,
                cwd,
                profile_letter.as_deref(),
                authoritative,
            )?
            .map(|mut spawn| {
                // A matched restart records the ORIGINAL request; the matched
                // letter lives in `effective_profile`, its provenance in the
                // carriers.
                if authoritative {
                    if let Some(original) = selected_requested_profile {
                        spawn.profile_resolution.requested_profile = original.to_string();
                    }
                }
                spawn.match_tier = tier.map(|tier| tier.as_wire_str().to_string());
                spawn.original_profile_letter = original_letter;
                spawn
            });
            (Some(agent_id), spawn)
        }
    };
    let resolved_agent_host_shell = if resolved_spawn.is_some() {
        Some(ResolvedAgentHostShell {
            program: cfg.default_shell.clone(),
            args: cfg.default_shell_args.clone(),
        })
    } else {
        None
    };
    Ok(RestartSelection {
        selected_agent_id,
        resolved_spawn,
        resolved_agent_host_shell,
    })
}
