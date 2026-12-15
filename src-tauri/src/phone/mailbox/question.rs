//! Agent-facing question board actions, delivered through the outbox like
//! `web-browser-*`. Only room replicas may use them; the caller's FQN owns the question.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::config::teams::agent_fqn_from_path;
use crate::phone::mailbox::browser::caller_session;
use crate::phone::mailbox::host::BrowserHost;
use crate::phone::mailbox::poller::MailboxPoller;
use crate::phone::mailbox::InternalSystemTarget;
use crate::phone::types::OutboxMessage;
use crate::question_board::store::{QuestionBoardStatus, QuestionStore};
use crate::question_board::{NewQuestion, Owner, QuestionBoardError, QuestionView};

pub(crate) const QUESTION_POST_ACTION: &str = "question-post";
pub(crate) const QUESTION_REPLY_ACTION: &str = "question-reply";
pub(crate) const QUESTION_CLOSE_ACTION: &str = "question-close";
pub(crate) const QUESTION_GET_ACTION: &str = "question-get";

pub(crate) fn is_question_action(action: Option<&str>) -> bool {
    matches!(
        action,
        Some(
            QUESTION_POST_ACTION
                | QUESTION_REPLY_ACTION
                | QUESTION_CLOSE_ACTION
                | QUESTION_GET_ACTION
        )
    )
}

#[derive(Debug, PartialEq, Eq)]
enum AgentRequest {
    Post(NewQuestion),
    Reply { id: i64, text: String },
    Close { id: i64 },
    Get { id: i64 },
}

#[derive(Deserialize)]
struct PostBody {
    question: String,
    level1: String,
    level2: String,
    options: Vec<String>,
    #[serde(default)]
    multiple: bool,
    #[serde(default)]
    blocking: bool,
}

#[derive(Deserialize)]
struct ReplyBody {
    id: i64,
    text: String,
}

#[derive(Deserialize)]
struct IdBody {
    id: i64,
}

fn parse_request(action: &str, body: &str) -> Result<AgentRequest, String> {
    let invalid = |error: serde_json::Error| format!("{action}: invalid request: {error}");
    match action {
        QUESTION_POST_ACTION => {
            let post: PostBody = serde_json::from_str(body).map_err(invalid)?;
            Ok(AgentRequest::Post(NewQuestion {
                question: post.question,
                level1: post.level1,
                level2: post.level2,
                options: post.options,
                multiple: post.multiple,
                blocking: post.blocking,
            }))
        }
        QUESTION_REPLY_ACTION => {
            let reply: ReplyBody = serde_json::from_str(body).map_err(invalid)?;
            Ok(AgentRequest::Reply {
                id: reply.id,
                text: reply.text,
            })
        }
        QUESTION_CLOSE_ACTION => {
            let close: IdBody = serde_json::from_str(body).map_err(invalid)?;
            Ok(AgentRequest::Close { id: close.id })
        }
        QUESTION_GET_ACTION => {
            let get: IdBody = serde_json::from_str(body).map_err(invalid)?;
            Ok(AgentRequest::Get { id: get.id })
        }
        _ => Err(format!("{action}: unknown question action")),
    }
}

/// One identity for ownership and delivery: a canonical room replica whose FQN matches.
fn poster_owner(cwd: &str) -> Result<Owner, String> {
    let fqn = agent_fqn_from_path(cwd);
    match InternalSystemTarget::for_context_alert(fqn.clone(), PathBuf::from(cwd)) {
        Ok(_) => Ok(Owner {
            fqn,
            root: cwd.to_string(),
        }),
        Err(reason) => Err(format!(
            "only room agents can use the question board: {reason}"
        )),
    }
}

fn ok_body(action: &str, id: i64) -> serde_json::Value {
    serde_json::json!({"action": action, "status": "ok", "id": id})
}

enum Outcome {
    Changed {
        id: i64,
        status: QuestionBoardStatus,
    },
    Question(Box<QuestionView>),
}

/// Runs one store action; a change also reads the board status for the announcement.
fn run(
    store: &QuestionStore,
    owner: &Owner,
    request: AgentRequest,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<Outcome, QuestionBoardError> {
    let id = match request {
        AgentRequest::Post(new) => store.post(owner, &new, now)?,
        AgentRequest::Reply { id, text } => {
            store.agent_reply(id, &owner.fqn, &text, now)?;
            id
        }
        AgentRequest::Close { id } => {
            store.agent_close(id, &owner.fqn, now)?;
            id
        }
        AgentRequest::Get { id } => {
            return store
                .get_owned(id, &owner.fqn)
                .map(|view| Outcome::Question(Box::new(view)));
        }
    };
    let status = store.status()?;
    Ok(Outcome::Changed { id, status })
}

impl MailboxPoller {
    pub(crate) async fn handle_question<S: BrowserHost>(
        &self,
        app: &S,
        path: &Path,
        msg: &OutboxMessage,
        is_app_outbox: bool,
    ) -> Result<(), String> {
        let action = msg.action.clone().unwrap_or_default();
        let Some(session) = caller_session(app, msg).await else {
            let reason =
                format!("{action} requires a valid session token; restart or respawn the session");
            return self.reject_message(path, msg, &reason).await;
        };
        let owner = match poster_owner(&session.working_directory) {
            Ok(owner) => owner,
            Err(e) => {
                return self
                    .reject_message(path, msg, &format!("{action}: {e}"))
                    .await
            }
        };
        let request = match parse_request(&action, &msg.body) {
            Ok(request) => request,
            Err(reason) => return self.reject_message(path, msg, &reason).await,
        };
        let store = match app.question_store() {
            Ok(store) => store,
            Err(e) => {
                return self
                    .reject_message(path, msg, &format!("{action}: {e}"))
                    .await
            }
        };
        let now = chrono::Utc::now();
        let joined = tokio::task::spawn_blocking(move || run(&store, &owner, request, now)).await;
        let result = match joined {
            Ok(result) => result.map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        let outcome = match result {
            Ok(outcome) => outcome,
            Err(e) => {
                return self
                    .reject_message(path, msg, &format!("{action}: {e}"))
                    .await
            }
        };
        let response = match outcome {
            Outcome::Changed { id, status } => {
                app.question_board_changed(status);
                ok_body(&action, id)
            }
            Outcome::Question(question) => {
                serde_json::json!({"action": action, "status": "ok", "question": question})
            }
        };
        self.write_action_response(app, path, msg, &response, is_app_outbox)
            .await
    }
}

#[cfg(test)]
mod tests;
