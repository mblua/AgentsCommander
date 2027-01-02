use super::ResponseCloseHelpers;
use crate::config::settings::agent::known_agent_field;
use crate::config::settings::AppSettings;
use serde_json::{json, Value};

/// Decode whole settings holding one agent with this field, and return the agent as saved.
fn saved_agent(helpers: Value) -> Value {
    let mut settings = serde_json::to_value(AppSettings::default()).unwrap();
    settings["agents"] = json!([{
        "id": "one", "label": "One", "color": "blue", "baseCommand": "tool",
        "responseCloseHelpers": helpers,
    }]);
    let decoded: AppSettings = serde_json::from_value(settings).unwrap();
    serde_json::to_value(decoded).unwrap()["agents"][0].clone()
}

#[test]
fn helpers_round_trip_and_enabled_defaults_to_true() {
    let rules = json!([
        {"pattern": "codebase-memory-mcp", "enabled": true},
        {"pattern": "acme-.*", "enabled": false},
    ]);
    assert_eq!(saved_agent(rules.clone())["responseCloseHelpers"], rules);
    assert_eq!(
        saved_agent(json!([{"pattern": "acme"}]))["responseCloseHelpers"],
        json!([{"pattern": "acme", "enabled": true}])
    );
}

#[test]
fn malformed_entries_are_kept_verbatim_beside_valid_ones() {
    let entries = json!([
        7,
        null,
        ["x"],
        ["x", true],
        {"pattern": 3},
        {"pattern": "x", "enabled": "yes"},
        {"pattern": "x", "enabled": true, "target": "path"},
        {"pattern": "acme", "enabled": true},
    ]);
    assert_eq!(
        saved_agent(entries.clone())["responseCloseHelpers"],
        entries
    );
}

#[test]
fn an_empty_list_or_a_value_that_is_not_an_array_is_not_saved() {
    for value in [
        json!([]),
        json!(null),
        json!("x"),
        json!({"pattern": "x"}),
        json!(1),
    ] {
        let saved = saved_agent(value.clone());
        assert_eq!(saved["id"], "one");
        assert!(saved.get("responseCloseHelpers").is_none(), "{value}");
    }
}

#[test]
fn only_enabled_readable_rules_of_the_same_agent_reach_the_probe() {
    let mut settings = serde_json::to_value(AppSettings::default()).unwrap();
    settings["agents"] = json!([
        {
            "id": "codex", "label": "Codex", "color": "blue", "baseCommand": "codex",
            "responseCloseHelpers": [
                {"pattern": "unreadable", "target": "path"},
                {"pattern": "off", "enabled": false},
                {"pattern": "codex-helper", "enabled": true},
            ],
        },
        {"id": "claude", "label": "Claude", "color": "red", "baseCommand": "claude"},
    ]);
    let settings: AppSettings = serde_json::from_value(settings).unwrap();
    assert_eq!(
        settings.response_close_helper_patterns(Some("codex")),
        ["codex-helper"]
    );
    for other in [Some("claude"), Some("Codex"), Some(""), None] {
        let patterns = settings.response_close_helper_patterns(other);
        assert!(patterns.is_empty(), "{other:?}: {patterns:?}");
    }
}

#[test]
fn more_than_sixteen_rules_approve_nothing() {
    for (count, approved) in [(16, 16), (17, 0)] {
        let rules = vec![json!({"pattern": "acme"}); count];
        let helpers: ResponseCloseHelpers = serde_json::from_value(json!(rules)).unwrap();
        assert_eq!(helpers.enabled_patterns().len(), approved, "{count} rules");
    }
}

#[test]
fn response_close_helpers_is_a_known_agent_field() {
    assert!(known_agent_field("responseCloseHelpers"));
}
