//! Question board: questions an agent asks the user, with their threads and states (#5886).
//!
//! Includes the domain types, input validation, the turn rule and FQN parsing. Does not
//! include storage (owned by `store`) or any Tauri, web, phone or CLI wiring.

use serde::{Deserialize, Serialize};

pub(crate) mod store;

pub(crate) const QUESTION_BOARD_CHANGED_EVENT: &str = "question_board_changed";

const QUESTION_MAX_CHARS: usize = 300;
const LEVEL1_MAX_LINES: usize = 5;
const LEVEL1_MAX_CHARS: usize = 2000;
const LEVEL2_MAX_LINES: usize = 10;
const LEVEL2_MAX_CHARS: usize = 4000;
const OPTIONS_MIN: usize = 2;
const OPTIONS_MAX: usize = 8;
const OPTION_MAX_CHARS: usize = 200;
const TEXT_MAX_CHARS: usize = 4000;

/// Lifecycle state of a question, stored as its kebab-case text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum QuestionState {
    Open,
    ClosedByAgent,
    ClosedByUser,
}

impl QuestionState {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::ClosedByAgent => "closed-by-agent",
            Self::ClosedByUser => "closed-by-user",
        }
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text {
            "open" => Some(Self::Open),
            "closed-by-agent" => Some(Self::ClosedByAgent),
            "closed-by-user" => Some(Self::ClosedByUser),
            _ => None,
        }
    }
}

/// Who wrote a thread message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Author {
    Agent,
    User,
    System,
}

impl Author {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::User => "user",
            Self::System => "system",
        }
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text {
            "agent" => Some(Self::Agent),
            "user" => Some(Self::User),
            "system" => Some(Self::System),
            _ => None,
        }
    }
}

/// Who is expected to write next on an open question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Turn {
    User,
    Agent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MessageView {
    pub(crate) id: i64,
    pub(crate) author: Author,
    pub(crate) text: String,
    pub(crate) picked: Vec<String>,
    pub(crate) created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct QuestionView {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) project_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) room_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) task_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) project_color: Option<String>,

    pub(crate) id: i64,
    pub(crate) owner_fqn: String,
    pub(crate) project: String,
    pub(crate) room: Option<String>,
    pub(crate) agent: String,
    pub(crate) question: String,
    pub(crate) level1: String,
    pub(crate) level2: String,
    pub(crate) options: Vec<String>,
    pub(crate) multiple: bool,
    pub(crate) blocking: bool,
    pub(crate) state: QuestionState,
    pub(crate) turn: Option<Turn>,
    pub(crate) created_at: String,
    pub(crate) closed_at: Option<String>,
    pub(crate) messages: Vec<MessageView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NewQuestion {
    pub(crate) question: String,
    pub(crate) level1: String,
    pub(crate) level2: String,
    pub(crate) options: Vec<String>,
    pub(crate) multiple: bool,
    pub(crate) blocking: bool,
}

/// The agent that owns a question: its FQN and its agent root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Owner {
    pub(crate) fqn: String,
    pub(crate) root: String,
}

/// Where a notice about a user action on a question must go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NoticeTarget {
    pub(crate) owner_fqn: String,
    pub(crate) owner_root: String,
    pub(crate) agent: String,
}

/// The user action a pending notice reports (#5904). Stored as kebab-case text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NoticeKind {
    Answered,
    ClosedByUser,
}

impl NoticeKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Answered => "answered",
            Self::ClosedByUser => "closed-by-user",
        }
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text {
            "answered" => Some(Self::Answered),
            "closed-by-user" => Some(Self::ClosedByUser),
            _ => None,
        }
    }
}

/// A notice whose final outcome is not recorded yet (#5904). Kept in the store, so it
/// survives an app restart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingNotice {
    /// Row id in `question_pending_notices`.
    pub(crate) id: i64,
    pub(crate) question_id: i64,
    pub(crate) kind: NoticeKind,
    pub(crate) target: NoticeTarget,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum QuestionBoardError {
    #[error("question #{0} does not exist")]
    NotFound(i64),
    #[error("question #{0} belongs to another agent")]
    NotOwner(i64),
    #[error("question #{id} is {state}")]
    WrongState { id: i64, state: &'static str },
    #[error("{0}")]
    Invalid(String),
    #[error("question board storage error: {0}")]
    Storage(String),
}

fn invalid(message: String) -> QuestionBoardError {
    QuestionBoardError::Invalid(message)
}

/// `None` unless open; otherwise the user goes first and after an agent message, and the
/// agent goes after a user message. System messages never move the turn.
pub(crate) fn turn(state: QuestionState, messages: &[MessageView]) -> Option<Turn> {
    let last = messages
        .iter()
        .rev()
        .find(|message| message.author != Author::System);
    turn_after(state, last.map(|message| message.author))
}

fn turn_after(state: QuestionState, last: Option<Author>) -> Option<Turn> {
    if state != QuestionState::Open {
        return None;
    }
    match last {
        Some(Author::User) => Some(Turn::Agent),
        _ => Some(Turn::User),
    }
}

/// Splits `project[:room]/agent` at the last `/`, then the left side at the first `:`.
/// Without `/` the whole FQN is both project and agent.
pub(crate) fn split_fqn(fqn: &str) -> (&str, Option<&str>, &str) {
    let Some((left, agent)) = fqn.rsplit_once('/') else {
        return (fqn, None, fqn);
    };
    match left.split_once(':') {
        Some((project, room)) => (project, Some(room), agent),
        None => (left, None, agent),
    }
}

fn line_count(text: &str) -> usize {
    text.strip_suffix('\n').unwrap_or(text).split('\n').count()
}

fn is_single_line(text: &str) -> bool {
    !text.contains('\n') && !text.contains('\r')
}

fn check_chars(field: &str, text: &str, max: usize) -> Result<(), QuestionBoardError> {
    let chars = text.chars().count();
    if chars > max {
        return Err(invalid(format!(
            "{field} has {chars} characters; the maximum is {max}"
        )));
    }
    Ok(())
}

fn check_level(
    field: &str,
    text: &str,
    lines: usize,
    chars: usize,
) -> Result<(), QuestionBoardError> {
    if text.trim().is_empty() {
        return Err(invalid(format!("{field} is empty")));
    }
    let count = line_count(text);
    if count > lines {
        return Err(invalid(format!(
            "{field} has {count} lines; the maximum is {lines}"
        )));
    }
    check_chars(field, text, chars)
}

fn check_options(options: &[String]) -> Result<(), QuestionBoardError> {
    let count = options.len();
    if count < OPTIONS_MIN {
        return Err(invalid(format!(
            "there are {count} options; the minimum is {OPTIONS_MIN}"
        )));
    }
    if count > OPTIONS_MAX {
        return Err(invalid(format!(
            "there are {count} options; the maximum is {OPTIONS_MAX}"
        )));
    }
    for (index, option) in options.iter().enumerate() {
        let field = format!("option {}", index + 1);
        let trimmed = option.trim();
        if trimmed.is_empty() {
            return Err(invalid(format!("{field} is empty")));
        }
        if !is_single_line(trimmed) {
            return Err(invalid(format!("{field} must be a single line")));
        }
        check_chars(&field, trimmed, OPTION_MAX_CHARS)?;
        if options[..index]
            .iter()
            .any(|earlier| earlier.trim() == trimmed)
        {
            return Err(invalid(format!("option \"{trimmed}\" is repeated")));
        }
    }
    Ok(())
}

pub(crate) fn validate_new(new: &NewQuestion) -> Result<(), QuestionBoardError> {
    let question = new.question.trim();
    if question.is_empty() {
        return Err(invalid("question is empty".to_string()));
    }
    if !is_single_line(question) {
        return Err(invalid("question must be a single line".to_string()));
    }
    check_chars("question", question, QUESTION_MAX_CHARS)?;
    check_level("level1", &new.level1, LEVEL1_MAX_LINES, LEVEL1_MAX_CHARS)?;
    check_level("level2", &new.level2, LEVEL2_MAX_LINES, LEVEL2_MAX_CHARS)?;
    check_options(&new.options)
}

/// Returns the trimmed text; it may be empty.
pub(crate) fn validate_text(text: &str) -> Result<String, QuestionBoardError> {
    let trimmed = text.trim();
    check_chars("text", trimmed, TEXT_MAX_CHARS)?;
    Ok(trimmed.to_string())
}

pub(crate) fn validate_pick(
    options: &[String],
    multiple: bool,
    picked: &[String],
) -> Result<(), QuestionBoardError> {
    if !multiple && picked.len() > 1 {
        return Err(invalid("this question allows only one choice".to_string()));
    }
    for (index, value) in picked.iter().enumerate() {
        if !options.contains(value) {
            return Err(invalid(format!("\"{value}\" is not one of the options")));
        }
        if picked[..index].contains(value) {
            return Err(invalid(format!("\"{value}\" is picked more than once")));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
