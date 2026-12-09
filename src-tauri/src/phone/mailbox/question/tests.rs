use super::*;
use serde_json::json;

const ACTIONS: [&str; 4] = [
    QUESTION_POST_ACTION,
    QUESTION_REPLY_ACTION,
    QUESTION_CLOSE_ACTION,
    QUESTION_GET_ACTION,
];

#[test]
fn ok_body_is_the_exact_object_with_the_id() {
    assert_eq!(
        ok_body("question-post", 41),
        json!({"action": "question-post", "status": "ok", "id": 41})
    );
}

#[test]
fn is_question_action_accepts_only_the_four_actions() {
    for action in ACTIONS {
        assert!(is_question_action(Some(action)), "{action}");
    }
    assert!(!is_question_action(Some("raise-hand")));
    assert!(!is_question_action(None));
}

#[test]
fn parse_post_reads_every_field() {
    let body = json!({
        "question": "Q?",
        "level1": "short",
        "level2": "long",
        "options": ["a", "b"],
        "multiple": true,
        "blocking": true,
    });
    let parsed = parse_request(QUESTION_POST_ACTION, &body.to_string()).unwrap();
    let expected = NewQuestion {
        question: "Q?".into(),
        level1: "short".into(),
        level2: "long".into(),
        options: vec!["a".into(), "b".into()],
        multiple: true,
        blocking: true,
    };
    assert_eq!(parsed, AgentRequest::Post(expected));
}

#[test]
fn parse_post_defaults_multiple_and_blocking_to_false() {
    let body = json!({"question": "Q?", "level1": "s", "level2": "l", "options": ["a", "b"]});
    let AgentRequest::Post(new) = parse_request(QUESTION_POST_ACTION, &body.to_string()).unwrap()
    else {
        panic!("expected a post request");
    };
    assert!(!new.multiple);
    assert!(!new.blocking);
}

#[test]
fn parse_reply_close_and_get() {
    let reply = json!({"id": 7, "text": "done"}).to_string();
    assert_eq!(
        parse_request(QUESTION_REPLY_ACTION, &reply).unwrap(),
        AgentRequest::Reply {
            id: 7,
            text: "done".into()
        }
    );
    let id = json!({"id": 9}).to_string();
    assert_eq!(
        parse_request(QUESTION_CLOSE_ACTION, &id).unwrap(),
        AgentRequest::Close { id: 9 }
    );
    assert_eq!(
        parse_request(QUESTION_GET_ACTION, &id).unwrap(),
        AgentRequest::Get { id: 9 }
    );
}

#[test]
fn parse_rejects_a_missing_id() {
    let cases = [
        (QUESTION_REPLY_ACTION, json!({"text": "t"})),
        (QUESTION_CLOSE_ACTION, json!({})),
        (QUESTION_GET_ACTION, json!({})),
    ];
    for (action, body) in cases {
        let error = parse_request(action, &body.to_string()).unwrap_err();
        assert!(
            error.starts_with(&format!("{action}: invalid request: ")),
            "{error}"
        );
        assert!(error.contains("missing field `id`"), "{error}");
    }
}

#[test]
fn parse_rejects_wrong_field_types() {
    let cases = [
        (
            QUESTION_POST_ACTION,
            json!({"question": "Q?", "level1": "s", "level2": "l", "options": "a"}),
        ),
        (
            QUESTION_POST_ACTION,
            json!({"question": "Q?", "level1": "s", "level2": "l", "options": ["a", "b"],
                "blocking": "yes"}),
        ),
        (QUESTION_REPLY_ACTION, json!({"id": 1, "text": 5})),
        (QUESTION_CLOSE_ACTION, json!({"id": "1"})),
        (QUESTION_GET_ACTION, json!({"id": 1.5})),
    ];
    for (action, body) in cases {
        let error = parse_request(action, &body.to_string()).unwrap_err();
        assert!(
            error.starts_with(&format!("{action}: invalid request: ")),
            "{error}"
        );
    }
    let error = parse_request(QUESTION_GET_ACTION, "not json").unwrap_err();
    assert!(
        error.starts_with("question-get: invalid request: "),
        "{error}"
    );
}

#[test]
fn poster_owner_accepts_a_room_replica() {
    let temp = tempfile::tempdir().unwrap();
    let replica = temp.path().join("project/.ac/room-1-team/__agent_a");
    std::fs::create_dir_all(&replica).unwrap();
    let cwd = replica.to_str().unwrap();
    let owner = poster_owner(cwd).unwrap();
    assert_eq!(owner.fqn, "project:room-1-team/a");
    assert_eq!(owner.root, cwd);
}

#[test]
fn poster_owner_rejects_origin_agents_and_plain_dirs() {
    let temp = tempfile::tempdir().unwrap();
    let origin = temp.path().join("p/.ac/_agent_a");
    let plain = temp.path().join("plain");
    for dir in [origin, plain] {
        std::fs::create_dir_all(&dir).unwrap();
        let error = poster_owner(dir.to_str().unwrap()).unwrap_err();
        assert!(
            error.starts_with("only room agents can use the question board"),
            "{error}"
        );
    }
}
