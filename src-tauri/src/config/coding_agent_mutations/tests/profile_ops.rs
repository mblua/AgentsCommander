use super::*;
use crate::config::coding_agent_profiles::{
    agent_profiles_view, profile_letter, profile_slot_holders, ProfilePatch,
};
use crate::config::settings::{
    empty_profile_cell, validate_and_repair_settings, CodingAgentProfilesConfig, ProfileCellConfig,
    ProfileSlotConfig,
};
use std::collections::BTreeMap;

// ---- fixtures ------------------------------------------------------------

/// `a1` (claude) and `a2` (codex), added through the op layer (ordered and validated).
fn base() -> AppSettings {
    let mut s = AppSettings::default();
    apply_coding_agent_op(&mut s, &add(agent("a1", "One", "claude"))).unwrap();
    apply_coding_agent_op(&mut s, &add(agent("a2", "Two", "codex"))).unwrap();
    s
}

fn validated(mut s: AppSettings) -> AppSettings {
    validate_and_repair_settings(&mut s).unwrap();
    s
}

fn cell(args: &str, enabled: bool) -> ProfileCellConfig {
    ProfileCellConfig {
        enabled,
        command: args.to_string(),
        ..empty_profile_cell()
    }
}

fn put_cell(s: &mut AppSettings, agent_id: &str, letter: &str, c: ProfileCellConfig) {
    s.coding_agent_profiles
        .profiles_by_agent
        .entry(agent_id.to_string())
        .or_default()
        .insert(letter.to_string(), c);
}

fn put_label(s: &mut AppSettings, agent_id: &str, letter: &str, label: &str) {
    s.coding_agent_profiles
        .profile_labels_by_agent
        .entry(agent_id.to_string())
        .or_default()
        .insert(letter.to_string(), label.to_string());
}

fn put_slot(s: &mut AppSettings, letter: &str, label: &str) {
    s.coding_agent_profiles.profile_slots.insert(
        letter.to_string(),
        ProfileSlotConfig {
            label: label.to_string(),
        },
    );
}

fn cell_of(s: &AppSettings, agent_id: &str, letter: &str) -> Option<ProfileCellConfig> {
    s.coding_agent_profiles
        .profiles_by_agent
        .get(agent_id)
        .and_then(|cells| cells.get(letter))
        .cloned()
}

fn label_of(s: &AppSettings, agent_id: &str, letter: &str) -> Option<String> {
    s.coding_agent_profiles
        .profile_labels_by_agent
        .get(agent_id)
        .and_then(|labels| labels.get(letter))
        .cloned()
}

fn agents_json(s: &AppSettings) -> serde_json::Value {
    serde_json::to_value(&s.agents).unwrap()
}

fn args(text: &str) -> ProfilePatch {
    ProfilePatch {
        additional_arguments: Some(text.to_string()),
        ..ProfilePatch::default()
    }
}

fn label(text: &str) -> ProfilePatch {
    ProfilePatch {
        label: Some(text.to_string()),
        ..ProfilePatch::default()
    }
}

fn p_add(agent_id: &str, letter: &str, patch: ProfilePatch) -> CodingAgentOp {
    CodingAgentOp::ProfileAdd {
        agent_id: agent_id.to_string(),
        letter: letter.to_string(),
        patch,
    }
}

fn p_update(agent_id: &str, letter: &str, patch: ProfilePatch) -> CodingAgentOp {
    CodingAgentOp::ProfileUpdate {
        agent_id: agent_id.to_string(),
        letter: letter.to_string(),
        patch,
    }
}

fn p_clear(agent_id: &str, letter: &str) -> CodingAgentOp {
    CodingAgentOp::ProfileClear {
        agent_id: agent_id.to_string(),
        letter: letter.to_string(),
    }
}

fn p_remove(letter: &str) -> CodingAgentOp {
    CodingAgentOp::ProfileRemove {
        letter: letter.to_string(),
    }
}

fn set_cell(p: &mut CodingAgentProfilesConfig, agent_id: &str, letter: &str, c: ProfileCellConfig) {
    p.profiles_by_agent
        .entry(agent_id.to_string())
        .or_default()
        .insert(letter.to_string(), c);
}

fn set_label(p: &mut CodingAgentProfilesConfig, agent_id: &str, letter: &str, text: &str) {
    p.profile_labels_by_agent
        .entry(agent_id.to_string())
        .or_default()
        .insert(letter.to_string(), text.to_string());
}

fn in_use_message(letter: &str, holders: &str) -> String {
    format!(
        "profile '{letter}' is in use by coding agent(s): {holders}; run 'coding-agent profile \
         clear --id <id> --letter {letter}' for each, then retry"
    )
}

// ---- add -----------------------------------------------------------------

#[test]
fn profile_add_creates_slot_and_cell() {
    let mut s = base();
    put_slot(&mut s, "C", "");
    put_cell(&mut s, "a2", "C", cell("--x", true));
    put_label(&mut s, "a2", "C", "Other");
    let mut s = validated(s);
    let before = s.coding_agent_profiles.clone();
    let before_agents = agents_json(&s);

    let patch = ProfilePatch {
        additional_arguments: Some("--model x".into()),
        env: Some(BTreeMap::from([("K".to_string(), "v".to_string())])),
        notes: Some("fast notes".into()),
        enabled: None,
        label: Some("Fast".into()),
    };
    let out = apply_coding_agent_op(&mut s, &p_add("a1", "B", patch)).unwrap();

    assert_eq!(out.op, "profileAdd");
    let written = cell_of(&s, "a1", "B").expect("a1:B written");
    assert!(written.enabled);
    assert_eq!(written.command, "--model x");
    assert_eq!(written.env, BTreeMap::from([("K".into(), "v".into())]));
    assert_eq!(written.notes, "fast notes");
    let profile = out.profile.expect("profile outcome");
    assert_eq!(profile.letter, "B");
    assert_eq!(profile.agent_id.as_deref(), Some("a1"));
    assert_eq!(profile.cell.as_ref(), Some(&written));
    assert_eq!(profile.label.as_deref(), Some("Fast"));

    let mut expected = before;
    expected.profile_slots.insert(
        "B".into(),
        ProfileSlotConfig {
            label: String::new(),
        },
    );
    set_cell(&mut expected, "a1", "B", written);
    set_label(&mut expected, "a1", "B", "Fast");
    assert_eq!(
        s.coding_agent_profiles, expected,
        "only a1:B and slot B change"
    );
    assert_eq!(agents_json(&s), before_agents, "agents unchanged");
}

#[test]
fn profile_add_existing_cell_is_refused() {
    let mut s = base();
    let before = s.coding_agent_profiles.clone();
    let err = apply_coding_agent_op(&mut s, &p_add("a1", "A", args("--x"))).unwrap_err();
    assert_eq!(
        err,
        "profile 'a1:A' already exists; use 'coding-agent profile update'"
    );
    assert_eq!(s.coding_agent_profiles, before, "A refusal changes nothing");

    apply_coding_agent_op(&mut s, &p_add("a1", "B", args("--x"))).unwrap();
    let before = s.coding_agent_profiles.clone();
    let err = apply_coding_agent_op(&mut s, &p_add("a1", "B", args("--y"))).unwrap_err();
    assert_eq!(
        err,
        "profile 'a1:B' already exists; use 'coding-agent profile update'"
    );
    assert_eq!(s.coding_agent_profiles, before, "B refusal changes nothing");
}

#[test]
fn profile_ops_unknown_agent_use_unknown_agent_id_error() {
    let mut s = base();
    let expected = unknown_agent_id_error("zz", &s.agents);
    for op in [
        p_add("zz", "B", args("--x")),
        p_update("zz", "A", args("--x")),
        p_clear("zz", "A"),
    ] {
        let err = apply_coding_agent_op(&mut s, &op).unwrap_err();
        assert_eq!(err, expected, "{op:?}");
    }
}

#[test]
fn profile_letter_rejects_invalid() {
    for raw in ["", "AB", "1"] {
        assert_eq!(
            profile_letter(raw).unwrap_err(),
            format!("profile letter '{raw}' must be one letter A-Z")
        );
    }
    assert_eq!(profile_letter("b").unwrap(), "B");

    let mut s = base();
    let out = apply_coding_agent_op(&mut s, &p_add("a1", "b", args("--x"))).unwrap();
    assert_eq!(out.profile.unwrap().letter, "B");
    assert!(cell_of(&s, "a1", "B").is_some(), "lowercase b stored as B");
}

// ---- update --------------------------------------------------------------

#[test]
fn profile_update_patches_only_given_fields() {
    let mut s = base();
    put_slot(&mut s, "B", "");
    put_cell(
        &mut s,
        "a1",
        "B",
        ProfileCellConfig {
            env: BTreeMap::from([("K".into(), "v".into())]),
            notes: "keep".into(),
            preflight: Some("echo ok".into()),
            preflight_timeout_seconds: Some(30),
            ..cell("--model x", true)
        },
    );
    put_label(&mut s, "a1", "B", "Fast");
    let mut s = validated(s);
    let before = s.coding_agent_profiles.clone();
    let before_agents = agents_json(&s);

    let patch = ProfilePatch {
        enabled: Some(false),
        ..ProfilePatch::default()
    };
    let out = apply_coding_agent_op(&mut s, &p_update("a1", "B", patch)).unwrap();

    assert_eq!(out.op, "profileUpdate");
    let mut expected = before;
    let cells = expected.profiles_by_agent.get_mut("a1").unwrap();
    cells.get_mut("B").unwrap().enabled = false;
    assert_eq!(
        s.coding_agent_profiles, expected,
        "only a1:B enabled changed"
    );
    assert_eq!(agents_json(&s), before_agents);
    assert_eq!(label_of(&s, "a1", "B").as_deref(), Some("Fast"));
}

#[test]
fn profile_update_missing_cell_is_refused() {
    let mut s = base();
    let err = apply_coding_agent_op(&mut s, &p_update("a1", "Q", args("--x"))).unwrap_err();
    assert_eq!(
        err,
        "profile 'a1:Q' does not exist; use 'coding-agent profile add'"
    );
}

#[test]
fn profile_update_empty_patch_is_refused() {
    let mut s = base();
    let before = s.coding_agent_profiles.clone();
    let op = p_update("a1", "A", ProfilePatch::default());
    let err = apply_coding_agent_op(&mut s, &op).unwrap_err();
    assert_eq!(err, "profile update needs at least one change");
    assert_eq!(s.coding_agent_profiles, before);
}

#[test]
fn profile_add_banned_argument_is_rejected_by_validator() {
    let mut s = base();
    let result = apply_coding_agent_op(&mut s, &p_add("a1", "B", args("--continue")));
    assert!(result.is_err(), "claude --continue must be rejected");
}

// ---- clear ---------------------------------------------------------------

#[test]
fn profile_clear_removes_only_this_agents_cell_and_label() {
    let mut s = base();
    put_slot(&mut s, "B", "Slot");
    put_cell(&mut s, "a1", "B", cell("--x", true));
    put_label(&mut s, "a1", "B", "Mine");
    put_cell(&mut s, "a2", "B", cell("--y", true));
    let mut s = validated(s);
    let before = s.coding_agent_profiles.clone();
    let before_agents = agents_json(&s);

    let out = apply_coding_agent_op(&mut s, &p_clear("a1", "B")).unwrap();

    assert_eq!(out.op, "profileClear");
    let profile = out.profile.unwrap();
    assert_eq!(profile.agent_id.as_deref(), Some("a1"));
    assert_eq!(profile.cell, None);
    assert_eq!(profile.label, None);
    let mut expected = before;
    expected
        .profiles_by_agent
        .get_mut("a1")
        .unwrap()
        .remove("B");
    expected
        .profile_labels_by_agent
        .get_mut("a1")
        .unwrap()
        .remove("B");
    assert_eq!(s.coding_agent_profiles, expected, "slot B and a2:B remain");
    assert_eq!(agents_json(&s), before_agents);
}

#[test]
fn profile_clear_a_outcome_is_repaired_empty_cell() {
    let mut s = base();
    put_cell(&mut s, "a1", "A", cell("--x", true));
    put_label(&mut s, "a1", "A", "Main");
    let mut s = validated(s);

    let out = apply_coding_agent_op(&mut s, &p_clear("a1", "A")).unwrap();

    let written = cell_of(&s, "a1", "A").expect("repair re-creates a1:A");
    let profile = out.profile.unwrap();
    assert_eq!(profile.cell.as_ref(), Some(&written));
    assert_eq!(profile.label, None);
    let mut empty = empty_profile_cell();
    empty.id_hash.clone_from(&written.id_hash);
    empty.id_hash_debug.clone_from(&written.id_hash_debug);
    assert_eq!(written, empty);
}

// ---- remove slot ---------------------------------------------------------

#[test]
fn profile_remove_in_use_is_refused() {
    let mut s = base();
    put_slot(&mut s, "B", "");
    put_cell(&mut s, "a2", "B", cell("", true));
    let mut s = validated(s);
    let before = s.coding_agent_profiles.clone();

    let err = apply_coding_agent_op(&mut s, &p_remove("B")).unwrap_err();

    assert!(
        err.starts_with("profile 'B' is in use by coding agent(s): a2"),
        "{err}"
    );
    assert_eq!(err, in_use_message("B", "a2"));
    assert_eq!(s.coding_agent_profiles, before, "nothing changed");
}

#[test]
fn profile_remove_unheld_deletes_slot_everywhere() {
    let mut s = base();
    put_slot(&mut s, "B", "");
    put_slot(&mut s, "C", "");
    put_cell(&mut s, "gone", "B", cell("", true));
    put_cell(&mut s, "a1", "B", cell("", false));
    put_label(&mut s, "gone", "B", "Old");
    put_label(&mut s, "a1", "C", "Keep");
    s.coding_agent_profiles
        .default_profile_by_agent
        .insert("a1".into(), "B".into());
    let mut s = validated(s);
    let before = s.coding_agent_profiles.clone();
    let before_agents = agents_json(&s);
    assert!(
        cell_of(&s, "gone", "B").is_some(),
        "fixture keeps the dead cell"
    );

    let out = apply_coding_agent_op(&mut s, &p_remove("B")).unwrap();

    assert_eq!(out.op, "profileRemove");
    assert_eq!(out.profile.unwrap().agent_id, None);
    let p = &s.coding_agent_profiles;
    assert!(!p.profile_slots.contains_key("B"));
    assert_eq!(cell_of(&s, "gone", "B"), None);
    assert_eq!(cell_of(&s, "a1", "B"), None);
    assert_eq!(label_of(&s, "gone", "B"), None);
    assert_eq!(
        p.default_profile_by_agent,
        BTreeMap::from([("a1".to_string(), "B".to_string())])
    );
    assert!(p.profile_slots.contains_key("C"));
    assert_eq!(label_of(&s, "a1", "C").as_deref(), Some("Keep"));

    let mut expected = before;
    expected.profile_slots.remove("B");
    expected
        .profiles_by_agent
        .get_mut("gone")
        .unwrap()
        .remove("B");
    expected
        .profiles_by_agent
        .get_mut("a1")
        .unwrap()
        .remove("B");
    expected
        .profile_labels_by_agent
        .get_mut("gone")
        .unwrap()
        .remove("B");
    assert_eq!(s.coding_agent_profiles, expected);
    assert_eq!(agents_json(&s), before_agents);
}

#[test]
fn profile_remove_a_is_refused() {
    let mut s = base();
    let err = apply_coding_agent_op(&mut s, &p_remove("a")).unwrap_err();
    assert_eq!(err, "profile A cannot be deleted");
}

#[test]
fn profile_remove_unknown_letter_is_refused() {
    let mut s = base();
    let err = apply_coding_agent_op(&mut s, &p_remove("Q")).unwrap_err();
    assert_eq!(err, "profile 'Q' does not exist");
}

// ---- holder rule and read view ---------------------------------------------

#[test]
fn profile_holder_rule_matches_gui() {
    let mut p = CodingAgentProfilesConfig::default();
    set_cell(&mut p, "x1", "B", cell("", true));
    set_cell(&mut p, "x2", "B", cell("", false));
    let notes = ProfileCellConfig {
        notes: "n".into(),
        ..cell("", false)
    };
    set_cell(&mut p, "x3", "B", notes);
    let env = ProfileCellConfig {
        env: BTreeMap::from([("K".into(), "v".into())]),
        ..cell("", false)
    };
    set_cell(&mut p, "x4", "B", env);
    set_cell(&mut p, "x5", "B", cell("--a", false));
    set_label(&mut p, "x6", "B", "L");
    set_cell(&mut p, "dead", "B", cell("--a", true));
    set_label(&mut p, "dead", "B", "L");

    let live = ["x6", "x5", "x4", "x3", "x2", "x1"];
    assert_eq!(
        profile_slot_holders(&p, &live, "B"),
        ["x6", "x5", "x4", "x3", "x1"],
        "enabled empty holds; disabled empty does not; dead agent never holds"
    );
}

#[test]
fn agent_profiles_view_lists_gui_created_cell() {
    let s = base();
    let mut value = serde_json::to_value(&s).unwrap();
    value["codingAgentProfiles"] = serde_json::json!({
        "schemaVersion": 2,
        "profileSlots": { "A": { "label": "" }, "B": { "label": "Fast" } },
        "defaultProfileByAgent": { "a1": "B" },
        "profilesByAgent": {
            "a1": {
                "A": { "enabled": true, "command": "--verbose", "env": {}, "notes": "" },
                "B": {
                    "enabled": true,
                    "additionalArguments": "--model x",
                    "env": { "K": "v" },
                    "notes": "gui"
                }
            },
            "a2": { "A": { "enabled": true, "additionalArguments": "", "env": {}, "notes": "" } }
        },
        "profileLabelsByAgent": { "a1": { "A": "Main" } }
    });
    let s: AppSettings = serde_json::from_value(value).unwrap();

    let view = agent_profiles_view(&s, "a1").unwrap();
    assert_eq!(view["agentId"], "a1");
    assert_eq!(view["defaultProfile"], "B");
    let rows = view["profiles"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["letter"], "A");
    assert_eq!(rows[0]["label"], "Main");
    assert_eq!(rows[0]["inUse"], true);
    assert_eq!(rows[0]["cell"]["additionalArguments"], "--verbose");
    assert_eq!(rows[1]["letter"], "B");
    assert_eq!(rows[1]["label"], "Fast");
    assert_eq!(rows[1]["inUse"], true);
    assert_eq!(rows[1]["cell"]["additionalArguments"], "--model x");
    assert_eq!(rows[1]["cell"]["env"]["K"], "v");
    assert_eq!(rows[1]["cell"]["notes"], "gui");

    let other = agent_profiles_view(&s, "a2").unwrap();
    assert_eq!(other["defaultProfile"], serde_json::Value::Null);
    assert_eq!(other["profiles"][1]["letter"], "B");
    assert_eq!(other["profiles"][1]["cell"], serde_json::Value::Null);
    assert_eq!(other["profiles"][1]["inUse"], false);
    assert_eq!(other["profiles"][1]["label"], "Fast");
    assert!(agent_profiles_view(&s, "A1").is_none(), "exact id only");
}

// ---- wire ------------------------------------------------------------------

#[test]
fn profile_op_wire_round_trip() {
    let cases = [
        (p_add("a1", "B", args("--x")), "profileAdd"),
        (p_update("a1", "B", label("Fast")), "profileUpdate"),
        (p_clear("a1", "B"), "profileClear"),
        (p_remove("B"), "profileRemove"),
    ];
    for (op, kind) in cases {
        let value = serde_json::to_value(&op).unwrap();
        assert_eq!(value["kind"], kind);
        assert_eq!(value["letter"], "B");
        if kind == "profileRemove" {
            assert!(value.get("agentId").is_none());
        } else {
            assert_eq!(value["agentId"], "a1", "{value}");
            assert!(value.get("agent_id").is_none());
        }
        let back: CodingAgentOp = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), value);
    }
    let add_value = serde_json::to_value(p_add("a1", "B", args("--x"))).unwrap();
    assert_eq!(
        add_value["patch"],
        serde_json::json!({ "additionalArguments": "--x" })
    );

    let legacy = serde_json::to_string(&add(agent("claude", "Claude", "claude"))).unwrap();
    let parsed: CodingAgentOp = serde_json::from_str(&legacy).unwrap();
    assert!(matches!(parsed, CodingAgentOp::Add { .. }));
    let remove: CodingAgentOp = serde_json::from_str(r#"{"kind":"remove","id":"a1"}"#).unwrap();
    assert!(matches!(remove, CodingAgentOp::Remove { .. }));
}

// ---- queue -----------------------------------------------------------------

#[test]
fn queue_applies_profile_add() {
    let dir = crate::config::settings::source_transition_test_root();
    let (requests, results) = coding_agent_queue_directories(dir.path());
    let path = write_request_file(&requests, "p1", 100, p_add("a1", "B", args("--model x")));
    let mut settings = base();
    let mut save = noop_save();

    let disp = process_coding_agent_request(&path, &results, 200, &mut settings, &mut save);

    assert_eq!(
        disp,
        RequestDisposition::Applied {
            op: "profileAdd",
            agent_id: Some("a1".to_string()),
        }
    );
    let result = read_coding_agent_result(&results, "p1").unwrap();
    assert!(result.ok);
    assert_eq!(result.op.as_deref(), Some("profileAdd"));
    let wire = serde_json::to_value(&result).unwrap();
    assert_eq!(wire["profile"]["cell"]["additionalArguments"], "--model x");
    assert_eq!(wire["profile"]["agentId"], "a1");
    assert!(
        cell_of(&settings, "a1", "B").is_some(),
        "written settings swapped in"
    );
}

#[test]
fn queue_rejects_profile_remove_in_use() {
    let dir = crate::config::settings::source_transition_test_root();
    let (requests, results) = coding_agent_queue_directories(dir.path());
    let path = write_request_file(&requests, "p2", 100, p_remove("B"));
    let mut settings = base();
    put_slot(&mut settings, "B", "");
    put_cell(&mut settings, "a2", "B", cell("", true));
    let mut settings = validated(settings);
    let mut saved = false;

    let disp = {
        let mut save = |s: &AppSettings| {
            saved = true;
            Ok(s.clone())
        };
        process_coding_agent_request(&path, &results, 200, &mut settings, &mut save)
    };

    assert_eq!(disp, RequestDisposition::Rejected);
    assert!(!saved, "save closure never called");
    let result = read_coding_agent_result(&results, "p2").unwrap();
    assert!(!result.ok);
    assert_eq!(result.error, Some(in_use_message("B", "a2")));
    assert_eq!(result.profile, None);
}

// ---- AC5 and trim rules ------------------------------------------------------

#[test]
fn profile_add_keeps_existing_slot_label_and_other_cells() {
    let mut s = base();
    put_slot(&mut s, "B", "Fast");
    put_cell(&mut s, "a2", "B", cell("--x", true));
    let mut s = validated(s);
    let before = s.coding_agent_profiles.clone();

    apply_coding_agent_op(&mut s, &p_add("a1", "B", args("--y"))).unwrap();

    assert_eq!(s.coding_agent_profiles.profile_slots["B"].label, "Fast");
    assert_eq!(
        cell_of(&s, "a2", "B").as_ref(),
        before.profiles_by_agent["a2"].get("B")
    );
    let view = agent_profiles_view(&s, "a2").unwrap();
    assert_eq!(view["profiles"][1]["letter"], "B");
    assert_eq!(view["profiles"][1]["label"], "Fast");
    let mut expected = before;
    set_cell(&mut expected, "a1", "B", cell_of(&s, "a1", "B").unwrap());
    assert_eq!(s.coding_agent_profiles, expected);
}

#[test]
fn profile_patch_trim_and_label_rules() {
    // (a) a blank label stores no own label.
    let mut s = base();
    apply_coding_agent_op(&mut s, &p_add("a1", "B", label("  "))).unwrap();
    assert_eq!(label_of(&s, "a1", "B"), None);
    // (b) a label is stored trimmed.
    apply_coding_agent_op(&mut s, &p_add("a1", "C", label(" Fast "))).unwrap();
    assert_eq!(label_of(&s, "a1", "C").as_deref(), Some("Fast"));
    // (c) an update with an empty label removes the key.
    apply_coding_agent_op(&mut s, &p_update("a1", "C", label(""))).unwrap();
    assert_eq!(label_of(&s, "a1", "C"), None);

    // (d) whitespace-only data does not hold a disabled cell.
    let mut p = CodingAgentProfilesConfig::default();
    set_cell(&mut p, "y1", "B", cell("  ", false));
    let blank_notes = ProfileCellConfig {
        notes: "  ".into(),
        ..cell("", false)
    };
    set_cell(&mut p, "y2", "B", blank_notes);
    set_cell(&mut p, "y3", "B", cell("", false));
    set_label(&mut p, "y3", "B", "   ");
    assert!(profile_slot_holders(&p, &["y1", "y2", "y3"], "B").is_empty());

    // (e) clearing nothing is an error.
    let err = apply_coding_agent_op(&mut s, &p_clear("a1", "Q")).unwrap_err();
    assert_eq!(err, "profile 'a1:Q' has nothing to clear");

    // (f) own label wins over the slot label; the slot label is the fallback.
    let mut s = base();
    put_slot(&mut s, "B", "Slot");
    put_cell(&mut s, "a1", "B", cell("", true));
    put_label(&mut s, "a1", "B", "Mine");
    put_cell(&mut s, "a2", "B", cell("", true));
    let s = validated(s);
    assert_eq!(
        agent_profiles_view(&s, "a1").unwrap()["profiles"][1]["label"],
        "Mine"
    );
    assert_eq!(
        agent_profiles_view(&s, "a2").unwrap()["profiles"][1]["label"],
        "Slot"
    );
}
