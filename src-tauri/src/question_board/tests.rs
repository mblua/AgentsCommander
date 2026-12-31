use super::*;

fn message(author: Author) -> MessageView {
    MessageView {
        id: 1,
        author,
        text: "t".to_string(),
        picked: Vec::new(),
        created_at: "2026-12-08T00:00:00Z".to_string(),
    }
}

fn lines(count: usize) -> String {
    vec!["line"; count].join("\n")
}

fn options(count: usize) -> Vec<String> {
    (1..=count).map(|index| format!("option {index}")).collect()
}

fn new_question() -> NewQuestion {
    NewQuestion {
        question: "Which one?".to_string(),
        level1: "Short context.".to_string(),
        level2: "Long context.".to_string(),
        options: options(2),
        multiple: false,
        blocking: true,
    }
}

fn rejected(new: &NewQuestion) -> String {
    match validate_new(new) {
        Err(QuestionBoardError::Invalid(message)) => message,
        other => panic!("expected Invalid, got {other:?}"),
    }
}

#[test]
fn turn_table() {
    let open = QuestionState::Open;
    assert_eq!(turn(open, &[]), Some(Turn::User));
    assert_eq!(turn(open, &[message(Author::Agent)]), Some(Turn::User));
    assert_eq!(
        turn(open, &[message(Author::Agent), message(Author::User)]),
        Some(Turn::Agent)
    );
    let user_then_system = [message(Author::User), message(Author::System)];
    assert_eq!(turn(open, &user_then_system), Some(Turn::Agent));
    assert_eq!(turn(open, &[message(Author::System)]), Some(Turn::User));
    assert_eq!(turn(QuestionState::ClosedByAgent, &[]), None);
    assert_eq!(
        turn(QuestionState::ClosedByUser, &[message(Author::User)]),
        None
    );
}

#[test]
fn split_fqn_shapes() {
    assert_eq!(
        split_fqn("AgentsCommander_iac:room-6-x/ac-dev"),
        ("AgentsCommander_iac", Some("room-6-x"), "ac-dev")
    );
    assert_eq!(split_fqn("proj/agent"), ("proj", None, "agent"));
    assert_eq!(split_fqn("lonely"), ("lonely", None, "lonely"));
}

#[test]
fn state_text_round_trips() {
    for state in [
        QuestionState::Open,
        QuestionState::ClosedByAgent,
        QuestionState::ClosedByUser,
    ] {
        assert_eq!(QuestionState::parse(state.as_str()), Some(state));
    }
    assert_eq!(QuestionState::parse("closed"), None);
}

#[test]
fn validate_new_accepts_boundaries() {
    let mut new = new_question();
    new.level1 = lines(5);
    new.level2 = lines(10);
    assert_eq!(validate_new(&new), Ok(()));
    new.level1 = format!("{}\n", lines(5));
    assert_eq!(validate_new(&new), Ok(()));
    new.options = options(8);
    assert_eq!(validate_new(&new), Ok(()));
}

#[test]
fn validate_new_rejects_line_limits() {
    let mut new = new_question();
    new.level1 = lines(6);
    assert_eq!(rejected(&new), "level1 has 6 lines; the maximum is 5");
    let mut new = new_question();
    new.level2 = lines(11);
    assert_eq!(rejected(&new), "level2 has 11 lines; the maximum is 10");
}

#[test]
fn validate_new_rejects_option_counts_and_duplicates() {
    let mut new = new_question();
    new.options = options(1);
    assert!(rejected(&new).contains("the minimum is 2"));
    new.options = options(9);
    assert!(rejected(&new).contains("the maximum is 8"));
    new.options = vec!["same".to_string(), " same ".to_string()];
    assert!(rejected(&new).contains("repeated"));
}

#[test]
fn validate_new_rejects_question_and_empty_levels() {
    let mut new = new_question();
    new.question = "first\nsecond".to_string();
    assert!(rejected(&new).contains("single line"));
    let mut new = new_question();
    new.level1 = "  ".to_string();
    assert_eq!(rejected(&new), "level1 is empty");
    let mut new = new_question();
    new.level2 = String::new();
    assert_eq!(rejected(&new), "level2 is empty");
}

#[test]
fn validate_text_trims_and_limits() {
    assert_eq!(validate_text("  hi \n"), Ok("hi".to_string()));
    assert_eq!(
        validate_text("x".repeat(4000).as_str()).map(|text| text.len()),
        Ok(4000)
    );
    assert!(matches!(
        validate_text(&"x".repeat(4001)),
        Err(QuestionBoardError::Invalid(_))
    ));
}

#[test]
fn validate_pick_single_multiple_unknown_duplicate() {
    let choices = options(3);
    let two = vec![choices[0].clone(), choices[1].clone()];
    assert_eq!(validate_pick(&choices, false, &two[..1]), Ok(()));
    assert!(validate_pick(&choices, false, &two).is_err());
    assert_eq!(validate_pick(&choices, true, &two), Ok(()));
    assert_eq!(validate_pick(&choices, false, &[]), Ok(()));
    assert!(validate_pick(&choices, true, &["unknown".to_string()]).is_err());
    let duplicate = vec![choices[0].clone(), choices[0].clone()];
    assert!(validate_pick(&choices, true, &duplicate).is_err());
}

#[test]
fn a_previous_engine_database_with_a_pending_wal_keeps_its_questions() {
    let database = include_bytes!("tests/fixtures/rusqlite-0.32.1/question-board.sqlite3");
    let wal = include_bytes!("tests/fixtures/rusqlite-0.32.1/question-board.sqlite3-wal");
    assert_eq!(database[96..100], 3_046_000_u32.to_be_bytes());
    let control = tempfile::tempdir().expect("tempdir");
    let path = control.path().join("question-board.sqlite3");
    std::fs::write(&path, database).expect("database");
    let conn = rusqlite::Connection::open(&path).expect("raw open");
    let only: String = conn
        .query_row("SELECT group_concat(question) FROM questions", [], |row| {
            row.get(0)
        })
        .expect("control");
    assert_eq!(only, "checkpointed");
    drop(conn);

    let live = tempfile::tempdir().expect("tempdir");
    let path = live.path().join("question-board.sqlite3");
    std::fs::write(&path, database).expect("database");
    std::fs::write(live.path().join("question-board.sqlite3-wal"), wal).expect("wal");
    let store = store::QuestionStore::open(path).expect("open");
    let views = store.list().expect("list");
    let texts: Vec<_> = views.iter().map(|view| view.question.as_str()).collect();
    assert_eq!(texts, ["only in wal", "checkpointed"]);
    for view in &views {
        assert_eq!(view.options, options(2));
        assert_eq!(view.level2, "Long context.");
    }
}
