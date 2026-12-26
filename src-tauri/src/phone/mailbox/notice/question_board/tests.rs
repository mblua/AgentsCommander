use super::*;

const ID_ERROR: &str = "Question board notice requires a positive question id, got";

#[test]
fn new_rejects_a_non_positive_question_id() {
    for id in [0, -1] {
        assert_eq!(
            QuestionNotice::new(QuestionNoticeKind::Answered, id),
            Err(format!("{ID_ERROR} {id}"))
        );
    }
}

#[test]
fn new_accepts_a_positive_question_id() {
    assert_eq!(
        QuestionNotice::new(QuestionNoticeKind::ClosedByUser, 41),
        Ok(QuestionNotice {
            kind: QuestionNoticeKind::ClosedByUser,
            question_id: 41,
        })
    );
}

#[test]
fn line_renders_both_kinds_with_the_question_id() {
    let warnings = crate::config::injected_messages::MessageWarnings::new();
    let line = |kind| QuestionNotice::new(kind, 41).unwrap().line(&warnings);
    let answered = line(QuestionNoticeKind::Answered);
    let closed = line(QuestionNoticeKind::ClosedByUser);
    for text in [&answered, &closed] {
        assert!(text.contains("#41"), "{text}");
        assert!(text.contains("--id 41"), "{text}");
    }
    assert!(answered.contains("answered"), "{answered}");
    assert!(closed.contains("closed-by-user"), "{closed}");
    assert_ne!(answered, closed);
}
