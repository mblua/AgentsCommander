//! The question board notice: "the user answered / closed your question #N".
//! It names only the injected-message registry and std, never its parent, so it
//! stays out of the module cycle.
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "#5886: P11 delivers question board notices; P11 removes this attribute"
    )
)]

use crate::config::injected_messages::render;
use crate::config::injected_messages::MessageWarnings;
use crate::config::injected_messages::QUESTION_ANSWERED_MESSAGE_ID;
use crate::config::injected_messages::QUESTION_CLOSED_BY_USER_MESSAGE_ID;
use crate::config::injected_messages::TOKEN_QUESTION;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum QuestionNoticeKind {
    Answered,
    ClosedByUser,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct QuestionNotice {
    pub(crate) kind: QuestionNoticeKind,
    pub(crate) question_id: i64,
}

impl QuestionNotice {
    /// Question ids start at 1, so zero or a negative id is a caller bug.
    pub(crate) fn new(kind: QuestionNoticeKind, question_id: i64) -> Result<Self, String> {
        if question_id <= 0 {
            return Err(format!(
                "Question board notice requires a positive question id, got {question_id}"
            ));
        }
        Ok(Self { kind, question_id })
    }

    pub(super) fn line(&self, warnings: &MessageWarnings) -> String {
        let id = match self.kind {
            QuestionNoticeKind::Answered => QUESTION_ANSWERED_MESSAGE_ID,
            QuestionNoticeKind::ClosedByUser => QUESTION_CLOSED_BY_USER_MESSAGE_ID,
        };
        let question = self.question_id.to_string();
        render(id, &[(TOKEN_QUESTION, question.as_str())], warnings)
    }
}

#[cfg(test)]
mod tests;
