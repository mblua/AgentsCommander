use super::*;
use crate::config::root_agent::ROOT_AGENT_SENDER;
use crate::phone::mailbox::handoff::is_permanent_delivery_error;
use crate::phone::mailbox::notice::{WakeDeliveryOrigin, ERR_INVALID_PEER_TEXT};
use crate::phone::mailbox::temp_room_outbox::validate_temp_room_sender_route;
use crate::phone::mailbox::wake_injection::{admit_peer_text, body_depends_on_backend};
use crate::phone::messaging::format_file_notification;
use crate::phone::types::{PtyInputEnterMode, PtyInputWirePayload, PTY_INPUT_VERSION};

const SAMPLE_NOTICE_PATH: &str = "/abs/room/messaging/20261228-120000-r5-lead-to-root-hi.md";

pub(crate) fn root_wake_test_message(
    id: &str,
    token: &str,
    from: &str,
    body: String,
) -> OutboxMessage {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "token": token,
        "from": from,
        "to": ROOT_AGENT_SENDER,
        "body": body,
        "mode": "wake",
        "preferredAgent": "auto",
        "priority": "normal",
        "timestamp": "2026-12-28T22:00:00Z",
    }))
    .expect("deserialize root wake test OutboxMessage")
}

fn positive_root_outbox_message() -> OutboxMessage {
    root_wake_test_message(
        "msg-root-001",
        "session-token-1",
        "proj-a:room-5-dev/lead",
        format_file_notification(SAMPLE_NOTICE_PATH),
    )
}

fn minimal_pty_input_wire_payload() -> PtyInputWirePayload {
    PtyInputWirePayload {
        version: PTY_INPUT_VERSION,
        text: "hi".to_string(),
        enter: PtyInputEnterMode::AgentSubmit,
        injection_id: "00000000-0000-4000-8000-000000000001".to_string(),
        op_id: "00000000-0000-4000-8000-000000000001".to_string(),
        issued_at: "2026-12-28T12:00:00Z".to_string(),
        expires_at: "2026-12-28T12:10:00Z".to_string(),
        nonce: "0123456789abcdef0123456789abcdef".to_string(),
        agent_id: None,
    }
}

#[test]
fn root_recipient_auth_accepts_only_live_replica_session_token() {
    assert_eq!(
        validate_root_recipient_auth(OutboxOrigin::Replica, false, true),
        Ok(())
    );

    for (origin, is_master, saw_session_token) in [
        (OutboxOrigin::Replica, false, false),
        (OutboxOrigin::Replica, true, false),
        (OutboxOrigin::Replica, true, true),
        (OutboxOrigin::Master, true, false),
        (OutboxOrigin::Master, false, true),
        (OutboxOrigin::Master, false, false),
        (OutboxOrigin::Master, true, true),
        (OutboxOrigin::CoManaged, false, false),
        (OutboxOrigin::CoManaged, false, true),
    ] {
        assert_eq!(
            validate_root_recipient_auth(origin, is_master, saw_session_token),
            Err(ERR_ROOT_TOKEN_REQUIRED),
            "origin={origin:?} is_master={is_master} saw_session_token={saw_session_token}"
        );
    }
}

#[test]
fn root_recipient_payload_accepts_positive_controls_and_rejects_single_field_mutations() {
    let base = positive_root_outbox_message();
    assert_eq!(base.to, ROOT_AGENT_SENDER);
    assert_eq!(base.mode, "wake");
    assert_eq!(base.preferred_agent, "auto");
    assert!(!base.get_output);
    assert!(base.command.is_none());
    assert!(base.action.is_none());
    assert!(base.requested_profile.is_none());
    assert!(base.pty_input.is_none());
    assert_eq!(validate_root_recipient_flags(&base), Ok(()));
    assert_eq!(validate_root_recipient_payload(&base), Ok(()));

    let mut empty_agent = base.clone();
    empty_agent.preferred_agent.clear();
    assert_eq!(validate_root_recipient_flags(&empty_agent), Ok(()));
    assert_eq!(validate_root_recipient_payload(&empty_agent), Ok(()));

    let mut clear_cmd = base.clone();
    clear_cmd.command = Some("clear".to_string());
    assert_eq!(
        validate_root_recipient_payload(&clear_cmd),
        Err("Messaging the Root Agent is file-based; --command is not allowed")
    );

    let mut compact_cmd = base.clone();
    compact_cmd.command = Some("compact".to_string());
    assert_eq!(
        validate_root_recipient_payload(&compact_cmd),
        Err("Messaging the Root Agent is file-based; --command is not allowed")
    );

    let mut action_msg = base.clone();
    action_msg.action = Some("custom".to_string());
    assert_eq!(
        validate_root_recipient_payload(&action_msg),
        Err("Messaging the Root Agent is file-based; action messages are not allowed")
    );

    let mut agent_override = base.clone();
    agent_override.preferred_agent = "codex".to_string();
    assert_eq!(
        validate_root_recipient_payload(&agent_override),
        Err("--agent cannot override the Root Agent's configured coding agent")
    );

    let mut profile_override = base.clone();
    profile_override.requested_profile = Some("B".to_string());
    assert_eq!(
        validate_root_recipient_payload(&profile_override),
        Err("--profile cannot override the Root Agent's configured profile")
    );

    let mut get_output = base.clone();
    get_output.get_output = true;
    assert_eq!(
        validate_root_recipient_payload(&get_output),
        Err("--get-output is not allowed when messaging the Root Agent")
    );

    let mut pty_input = base.clone();
    pty_input.pty_input = Some(minimal_pty_input_wire_payload());
    assert_eq!(
        validate_root_recipient_payload(&pty_input),
        Err("--pty-input is not allowed when messaging the Root Agent")
    );

    let mut plain_body = base;
    plain_body.body = "plain inline text".to_string();
    assert_eq!(validate_root_recipient_flags(&plain_body), Ok(()));
    assert_eq!(
        validate_root_recipient_payload(&plain_body),
        Err("Messaging the Root Agent is file-based; canonical file notification required")
    );
}

#[test]
fn temp_room_to_root_route_requires_non_master_live_session_token() {
    let paths: Vec<String> = Vec::new();
    assert_eq!(
        validate_temp_room_sender_route(ROOT_AGENT_SENDER, &paths, false, true),
        Ok(())
    );
    for (is_master, saw_session_token) in [(true, false), (false, false), (true, true)] {
        assert_eq!(
            validate_temp_room_sender_route(
                ROOT_AGENT_SENDER,
                &paths,
                is_master,
                saw_session_token
            ),
            Err("Temporary Room sender requires its live session token"),
            "is_master={is_master} saw_session_token={saw_session_token}"
        );
    }
    assert_eq!(
        validate_root_recipient_auth(OutboxOrigin::Master, false, true),
        Err(ERR_ROOT_TOKEN_REQUIRED)
    );
}

#[test]
fn root_target_pre_wake_admission_skips_backend_deferral_and_rejects_bad_chars() {
    let mut non_root = positive_root_outbox_message();
    non_root.to = "proj-a:room-5-dev/dev-rust".to_string();
    assert!(body_depends_on_backend(
        &non_root,
        WakeDeliveryOrigin::FilesystemPoller
    ));

    let root_msg = positive_root_outbox_message();
    assert!(!body_depends_on_backend(
        &root_msg,
        WakeDeliveryOrigin::FilesystemPoller
    ));
    assert!(admit_peer_text(
        &root_msg,
        &root_msg.body,
        WakeDeliveryOrigin::FilesystemPoller,
        false
    )
    .is_ok());

    for bad_path in [
        "/abs/room/messaging/bad\x1b[2J.md",
        "/abs/room/messaging/bad\u{202E}rtl.md",
    ] {
        let mut bad_msg = positive_root_outbox_message();
        bad_msg.body = format_file_notification(bad_path);
        let err = admit_peer_text(
            &bad_msg,
            &bad_msg.body,
            WakeDeliveryOrigin::FilesystemPoller,
            false,
        )
        .expect_err("control/bidi char must fail pre-wake peer text admission");
        assert!(err.starts_with(ERR_INVALID_PEER_TEXT), "{err}");
        assert!(is_permanent_delivery_error(&err), "{err}");
    }
}

#[test]
fn root_wake_deferred_error_classifier_matches_only_transient_deferrals() {
    assert!(is_root_wake_deferred_error(ERR_ROOT_WAKE_RESTORE_DEFERRED));
    assert!(is_root_wake_deferred_error(&format!(
        "{ERR_ROOT_WAKE_RESTORE_DEFERRED}: restore barrier active"
    )));
    assert!(is_root_wake_deferred_error("selectionCoordinatorBusy"));
    assert!(is_root_wake_deferred_error(
        &SelectionCoordinatorError::Busy.to_string()
    ));

    for non_deferred in [
        "selectionCoordinatorUnavailable",
        "selectionCoordinatorRecursiveSubmission",
        "selectionCoordinatorBusy: extra",
        "PTY write failed",
        "",
    ] {
        assert!(!is_root_wake_deferred_error(non_deferred), "{non_deferred}");
    }
}

#[test]
fn permanent_root_wake_error_classifier_wires_into_delivery_classifier() {
    let permanent_cases = [
        ERR_ROOT_WAKE_NOT_ALLOWED.to_string(),
        format!("{ERR_ROOT_WAKE_NOT_ALLOWED}: policy refused"),
        ERR_NO_RESOLVABLE_ROOT_AGENT.to_string(),
        format!("Cannot wake Root Agent: {ERR_NO_RESOLVABLE_ROOT_AGENT}"),
        "Invalid agent command from Root Agent settings: empty".to_string(),
        "unresolved_coding_agent_reference: 'codex' matches no configured coding agent".to_string(),
        "Cannot start this coding agent: AgentsCommander could not read /tmp/agents.json. \
         Fix or delete that file and restart."
            .to_string(),
        ERR_MULTIPLE_ROOT_SESSIONS.to_string(),
        format!("{ERR_MULTIPLE_ROOT_SESSIONS}: found 2 live records"),
    ];
    for error in &permanent_cases {
        assert!(is_permanent_root_wake_error(error), "{error}");
        assert!(is_permanent_delivery_error(error), "{error}");
    }

    let transient_cases = [
        ERR_ROOT_WAKE_RESTORE_DEFERRED,
        "selectionCoordinatorBusy",
        "selectionCoordinatorUnavailable",
        "PTY write timed out",
        "temporary claim contention",
    ];
    for error in transient_cases {
        assert!(!is_permanent_root_wake_error(error), "{error}");
        assert!(!is_permanent_delivery_error(error), "{error}");
    }
}
