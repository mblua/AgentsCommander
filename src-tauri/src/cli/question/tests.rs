use super::*;

use clap::Parser;
use serde_json::{json, Value};

fn session() -> SessionArgs {
    SessionArgs {
        token: Some("tok".to_string()),
        root: Some("root".to_string()),
        timeout: 15,
    }
}

fn post(options: &[&str], multiple: bool, blocking: bool) -> QuestionAction {
    QuestionAction::Post {
        session: session(),
        question: "Which?".to_string(),
        level1: "first".to_string(),
        level2: "more".to_string(),
        options: options.iter().map(|option| option.to_string()).collect(),
        multiple,
        blocking,
    }
}

fn built(action: QuestionAction) -> (&'static str, Value) {
    let (session, action, body) = build(action).expect("build should succeed");
    assert_eq!(session.token.as_deref(), Some("tok"));
    assert_eq!(session.root.as_deref(), Some("root"));
    assert_eq!(session.timeout, 15);
    (action, serde_json::from_str(&body).expect("body is JSON"))
}

#[test]
fn post_builds_body_with_flags_false() {
    let (action, body) = built(post(&["a", "b"], false, false));
    assert_eq!(action, QUESTION_POST_ACTION);
    let expected = json!({
        "question": "Which?", "level1": "first", "level2": "more",
        "options": ["a", "b"], "multiple": false, "blocking": false,
    });
    assert_eq!(body, expected);
}

#[test]
fn post_builds_body_with_flags_true() {
    let (action, body) = built(post(&["a", "b"], true, true));
    assert_eq!(action, QUESTION_POST_ACTION);
    let expected = json!({
        "question": "Which?", "level1": "first", "level2": "more",
        "options": ["a", "b"], "multiple": true, "blocking": true,
    });
    assert_eq!(body, expected);
}

#[test]
fn post_rejects_one_or_nine_options() {
    let nine = ["1", "2", "3", "4", "5", "6", "7", "8", "9"];
    for options in [&["only"][..], &nine[..]] {
        let error = build(post(options, false, false)).err();
        assert_eq!(
            error.as_deref(),
            Some("question post needs 2 to 8 --option values")
        );
    }
}

#[test]
fn reply_builds_body() {
    let reply = QuestionAction::Reply {
        session: session(),
        id: 7,
        text: "thanks".to_string(),
    };
    let (action, body) = built(reply);
    assert_eq!(action, QUESTION_REPLY_ACTION);
    assert_eq!(body, json!({ "id": 7, "text": "thanks" }));
}

#[test]
fn close_builds_body() {
    let (action, body) = built(QuestionAction::Close {
        session: session(),
        id: 3,
    });
    assert_eq!(action, QUESTION_CLOSE_ACTION);
    assert_eq!(body, json!({ "id": 3 }));
}

#[test]
fn get_builds_body() {
    let (action, body) = built(QuestionAction::Get {
        session: session(),
        id: 4,
    });
    assert_eq!(action, QUESTION_GET_ACTION);
    assert_eq!(body, json!({ "id": 4 }));
}

#[test]
fn post_parses_repeated_option_flags() {
    let parsed = crate::cli::Cli::try_parse_from([
        "agentscommander",
        "question",
        "post",
        "--token",
        "tok",
        "--root",
        "root",
        "--question",
        "Which?",
        "--level1",
        "first",
        "--level2",
        "more",
        "--option",
        "a",
        "--option",
        "b",
        "--blocking",
    ])
    .expect("clap should accept question post");
    let Some(crate::cli::Commands::Question(args)) = parsed.command else {
        panic!("expected Question subcommand");
    };
    let (action, body) = built(args.action);
    assert_eq!(action, QUESTION_POST_ACTION);
    let expected = json!({
        "question": "Which?", "level1": "first", "level2": "more",
        "options": ["a", "b"], "multiple": false, "blocking": true,
    });
    assert_eq!(body, expected);
}

fn parse_action(args: &[&str]) -> QuestionAction {
    let argv = ["agentscommander", "question"].iter().chain(args);
    let parsed = crate::cli::Cli::try_parse_from(argv).expect("clap should accept question");
    let Some(crate::cli::Commands::Question(parsed)) = parsed.command else {
        panic!("expected Question subcommand");
    };
    parsed.action
}

#[test]
fn post_parses_values_starting_with_hyphen() {
    let action = parse_action(&[
        "post",
        "--token",
        "tok",
        "--root",
        "root",
        "--question",
        "- which?",
        "--level1",
        "- a",
        "--level2",
        "-b",
        "--option",
        "- x",
        "--option",
        "--y",
        "--multiple",
    ]);
    let (action, body) = built(action);
    assert_eq!(action, QUESTION_POST_ACTION);
    let expected = json!({
        "question": "- which?", "level1": "- a", "level2": "-b",
        "options": ["- x", "--y"], "multiple": true, "blocking": false,
    });
    assert_eq!(body, expected);
}

#[test]
fn reply_parses_text_starting_with_hyphen() {
    let action = parse_action(&[
        "reply", "--token", "tok", "--root", "root", "--id", "7", "--text", "- done",
    ]);
    let (action, body) = built(action);
    assert_eq!(action, QUESTION_REPLY_ACTION);
    assert_eq!(body, json!({ "id": 7, "text": "- done" }));
}
