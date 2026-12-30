use super::*;

fn sample_bots() -> Vec<ConfiguredBotSummary> {
    vec![
        ConfiguredBotSummary {
            id: "bot-alpha".to_string(),
            label: "Alpha".to_string(),
        },
        ConfiguredBotSummary {
            id: "bot-beta".to_string(),
            label: "Beta".to_string(),
        },
    ]
}

#[test]
fn validate_transfer_note_handles_empty_whitespace_and_trimming() {
    assert_eq!(validate_transfer_note(None), Ok(None));
    assert_eq!(validate_transfer_note(Some("")), Ok(None));
    assert_eq!(validate_transfer_note(Some("   \t\n  ")), Ok(None));
    assert_eq!(
        validate_transfer_note(Some("  taking over deployment  ")),
        Ok(Some("taking over deployment".to_string()))
    );
}

#[test]
fn validate_transfer_note_enforces_max_char_length_on_unicode_scalars() {
    let ascii_exact = "a".repeat(TRANSFER_NOTE_MAX_CHARS);
    assert_eq!(
        validate_transfer_note(Some(&ascii_exact)),
        Ok(Some(ascii_exact))
    );

    let unicode_exact = "é".repeat(TRANSFER_NOTE_MAX_CHARS);
    assert_eq!(
        validate_transfer_note(Some(&unicode_exact)),
        Ok(Some(unicode_exact))
    );

    let too_long = "é".repeat(TRANSFER_NOTE_MAX_CHARS + 1);
    let err = validate_transfer_note(Some(&too_long))
        .expect_err("281 chars must exceed TRANSFER_NOTE_MAX_CHARS");
    assert!(err.contains("280"));
    assert!(err.contains("281"));
}

#[test]
fn validate_transfer_note_rejects_control_and_forbidden_pty_scalars() {
    let cases = [
        ("newline", "line1\nline2"),
        ("carriage-return", "line1\rline2"),
        ("tab", "col1\tcol2"),
        ("nul", "bad\u{0000}note"),
        ("bell", "bad\u{0007}note"),
        ("esc", "bad\u{001b}note"),
        ("del", "bad\u{007f}note"),
        ("c1-nel", "bad\u{0085}note"),
        ("arabic-letter-mark", "bad\u{061c}note"),
        ("lrm", "bad\u{200e}note"),
        ("rlm", "bad\u{200f}note"),
        ("line-separator", "bad\u{2028}note"),
        ("paragraph-separator", "bad\u{2029}note"),
        ("rlo-bidi-override", "bad\u{202e}note"),
        ("lri-bidi-isolate", "bad\u{2066}note"),
        ("pdi-bidi-isolate", "bad\u{2069}note"),
    ];
    for (name, input) in cases {
        assert!(
            validate_transfer_note(Some(input)).is_err(),
            "case '{name}' must be rejected"
        );
    }
}

#[test]
fn resolve_configured_bot_rejects_empty_and_mutually_exclusive_selectors() {
    let empty_err =
        resolve_configured_bot(&[], None, None).expect_err("empty configured bot list must fail");
    assert!(empty_err.contains("No Telegram bots are configured"));

    let bots = sample_bots();
    let both_err = resolve_configured_bot(&bots, Some("bot-alpha"), Some("Alpha"))
        .expect_err("specifying both --bot-id and --bot-label must fail");
    assert!(both_err.contains("--bot-id"));
    assert!(both_err.contains("--bot-label"));
}

#[test]
fn resolve_configured_bot_auto_selects_sole_bot_and_requires_selector_when_multiple() {
    let single = vec![ConfiguredBotSummary {
        id: "bot-only".to_string(),
        label: "Only".to_string(),
    }];
    let selected = resolve_configured_bot(&single, None, None).expect("sole bot resolves");
    assert_eq!(selected.id, "bot-only");

    let bots = sample_bots();
    let err = resolve_configured_bot(&bots, None, None)
        .expect_err("multiple bots without selector must fail");
    assert!(err.contains("Alpha (id=bot-alpha)"));
    assert!(err.contains("Beta (id=bot-beta)"));
    assert!(err.contains("--bot-id"));
    assert!(err.contains("--bot-label"));
}

#[test]
fn resolve_configured_bot_matches_id_and_label_and_disambiguates_duplicate_labels() {
    let bots = sample_bots();
    assert_eq!(
        resolve_configured_bot(&bots, Some("bot-beta"), None)
            .expect("exact id")
            .label,
        "Beta"
    );
    let missing_id =
        resolve_configured_bot(&bots, Some("bot-missing"), None).expect_err("unknown id must fail");
    assert!(missing_id.contains("Alpha (id=bot-alpha)"));

    assert_eq!(
        resolve_configured_bot(&bots, None, Some("Alpha"))
            .expect("unique label")
            .id,
        "bot-alpha"
    );
    let missing_label =
        resolve_configured_bot(&bots, None, Some("Gamma")).expect_err("unknown label must fail");
    assert!(missing_label.contains("Beta (id=bot-beta)"));

    let duplicates = vec![
        ConfiguredBotSummary {
            id: "bot-1".to_string(),
            label: "Shared".to_string(),
        },
        ConfiguredBotSummary {
            id: "bot-2".to_string(),
            label: "Shared".to_string(),
        },
    ];
    let dup_err = resolve_configured_bot(&duplicates, None, Some("Shared"))
        .expect_err("duplicate labels must demand --bot-id");
    assert!(dup_err.contains("--bot-id"));
    assert!(dup_err.contains("Shared (id=bot-1)"));
    assert!(dup_err.contains("Shared (id=bot-2)"));
}

#[test]
fn wire_types_enforce_camel_case_snake_case_and_deny_unknown_fields() {
    let req: TransferRequestBody =
        serde_json::from_str(r#"{"to":"proj:room-1/dev","botId":"bot-1","note":"handoff"}"#)
            .expect("valid TransferRequestBody");
    assert_eq!(req.to, "proj:room-1/dev");
    assert_eq!(req.bot_id.as_deref(), Some("bot-1"));
    assert_eq!(req.bot_label, None);
    assert_eq!(req.note.as_deref(), Some("handoff"));

    assert!(
        serde_json::from_str::<TransferRequestBody>(r#"{"to":"proj:room-1/dev","extra":1}"#)
            .is_err(),
        "TransferRequestBody must deny unknown fields"
    );

    let detach: DetachRequestBody = serde_json::from_str("{}").expect("empty DetachRequestBody");
    assert_eq!(detach.from, None);
    assert!(
        serde_json::from_str::<DetachRequestBody>(r#"{"unknownField":true}"#).is_err(),
        "DetachRequestBody must deny unknown fields"
    );

    let outcome = TransferOutcome {
        action: TELEGRAM_TRANSFER_ACTION.to_string(),
        status: TransferStatus::Transferred,
        bot_id: "bot-1".to_string(),
        bot_label: "OpsBot".to_string(),
        from: Some("proj:room-1/a".to_string()),
        from_session_id: Some("11111111-1111-1111-1111-111111111111".to_string()),
        to: Some("proj:room-1/b".to_string()),
        to_session_id: Some("22222222-2222-2222-2222-222222222222".to_string()),
        notifications: TransferNotifications {
            telegram_chat: ChatNoticeStatus {
                sent: true,
                error: None,
            },
            agent_notice: AgentNoticeStatus {
                sent: true,
                skipped: false,
                error: None,
            },
        },
    };
    let json = serde_json::to_value(&outcome).expect("serialize outcome");
    assert_eq!(json["action"], TELEGRAM_TRANSFER_ACTION);
    assert_eq!(json["status"], "transferred");
    assert_eq!(json["botId"], "bot-1");
    assert_eq!(json["botLabel"], "OpsBot");
    assert_eq!(
        json["fromSessionId"],
        "11111111-1111-1111-1111-111111111111"
    );
    assert_eq!(json["toSessionId"], "22222222-2222-2222-2222-222222222222");
    assert_eq!(json["notifications"]["telegramChat"]["sent"], true);
    assert_eq!(json["notifications"]["agentNotice"]["skipped"], false);

    assert_eq!(
        serde_json::to_value(TransferStatus::Assigned).expect("serialize assigned"),
        serde_json::json!("assigned")
    );
    assert_eq!(
        serde_json::to_value(TransferStatus::Detached).expect("serialize detached"),
        serde_json::json!("detached")
    );
    assert!(
        serde_json::from_str::<ChatNoticeStatus>(r#"{"sent":true,"error":null,"extra":1}"#)
            .is_err()
    );
    assert!(serde_json::from_str::<AgentNoticeStatus>(
        r#"{"sent":false,"skipped":true,"error":null,"extra":1}"#
    )
    .is_err());
    let roundtrip: TransferOutcome =
        serde_json::from_value(json).expect("roundtrip TransferOutcome");
    assert_eq!(roundtrip, outcome);
}

#[test]
fn format_chat_notice_matches_all_four_canonical_variants() {
    assert_eq!(
        format_chat_notice(
            TransferStatus::Transferred,
            "OpsBot",
            Some("proj:room-1/a"),
            Some("proj:room-1/b"),
            false,
            None,
        ),
        "[AgentsCommander] Telegram transferred: proj:room-1/a -> proj:room-1/b (bot: OpsBot)."
    );
    assert_eq!(
        format_chat_notice(
            TransferStatus::Transferred,
            "OpsBot",
            Some("proj:room-1/a"),
            Some("proj:room-1/b"),
            false,
            Some("watch CI"),
        ),
        "[AgentsCommander] Telegram transferred: proj:room-1/a -> proj:room-1/b \
         (bot: OpsBot). Note: watch CI"
    );
    assert_eq!(
        format_chat_notice(
            TransferStatus::Assigned,
            "OpsBot",
            None,
            Some("proj:room-1/b"),
            false,
            Some("fresh assign"),
        ),
        "[AgentsCommander] Telegram assigned to proj:room-1/b \
         by agentscommander://root-agent (bot: OpsBot). Note: fresh assign"
    );
    assert_eq!(
        format_chat_notice(
            TransferStatus::Detached,
            "OpsBot",
            Some("proj:room-1/a"),
            None,
            false,
            None,
        ),
        "[AgentsCommander] Telegram disconnected from proj:room-1/a (bot: OpsBot)."
    );
    assert_eq!(
        format_chat_notice(
            TransferStatus::Detached,
            "OpsBot",
            Some("proj:room-1/a"),
            None,
            true,
            Some("reclaiming bot"),
        ),
        "[AgentsCommander] Telegram revoked from proj:room-1/a \
         by agentscommander://root-agent (bot: OpsBot). Note: reclaiming bot"
    );
}

#[test]
fn format_agent_notice_matches_all_three_variants_with_crlf_suffix() {
    assert_eq!(
        format_agent_notice(
            TransferStatus::Transferred,
            "OpsBot",
            "bot-1",
            Some("proj:room-1/a"),
            Some("check PR"),
        ),
        "[AgentsCommander] Telegram bot 'OpsBot' (bot-1) has been transferred to this session \
         from proj:room-1/a. Incoming Telegram messages will now arrive here. \
         Handoff note: check PR\n\r"
    );
    assert_eq!(
        format_agent_notice(TransferStatus::Assigned, "OpsBot", "bot-1", None, None,),
        "[AgentsCommander] Telegram bot 'OpsBot' (bot-1) has been assigned to this session \
         by agentscommander://root-agent. Incoming Telegram messages will now arrive here.\n\r"
    );
    assert_eq!(
        format_agent_notice(
            TransferStatus::Detached,
            "OpsBot",
            "bot-1",
            Some("proj:room-1/a"),
            Some("shift over"),
        ),
        "[AgentsCommander] Telegram bot 'OpsBot' (bot-1) has been detached from this session \
         by agentscommander://root-agent. This session is no longer connected to Telegram. \
         Note: shift over\n\r"
    );
}
