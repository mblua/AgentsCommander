//! Web command dispatch for the question board page: `question_board_list`,
//! `question_board_answer`, `question_board_close`, `question_board_reopen`,
//! `question_board_set_room_hidden`, `question_board_status` and `question_board_view_changed`.
//! `dispatch_question_board_command` returns `None` for commands it
//! does not own. From its parent it names only `super::args`, so it stays out of the
//! `web::commands <-> agent_update_dispatch` cycle.

use std::future::Future;
use std::pin::Pin;

use serde_json::Value;

use super::args::{require_json, require_str};

/// The future every question board operation returns.
pub(crate) type BoxResult<'a> = Pin<Box<dyn Future<Output = Result<Value, String>> + Send + 'a>>;

/// Question board operations the page calls; the desktop app implements them.
pub(crate) trait QuestionBoardOperations: Send + Sync {
    fn question_board_list(&self) -> BoxResult<'_>;
    fn question_board_answer(&self, id: i64, picked: Vec<String>, text: String) -> BoxResult<'_>;
    fn question_board_close(&self, id: i64) -> BoxResult<'_>;
    fn question_board_reopen(&self, id: i64) -> BoxResult<'_>;
    fn question_board_set_room_hidden(&self, key: String, hidden: bool) -> BoxResult<'_>;
    fn question_board_status(&self) -> BoxResult<'_>;
    /// The page shows `project` and `room` now; an empty text means no filter.
    fn question_board_view_changed(&self, project: String, room: String) -> BoxResult<'_>;
}

pub(super) async fn dispatch_question_board_command<O: QuestionBoardOperations + ?Sized>(
    ops: &O,
    cmd: &str,
    args: &Value,
) -> Option<Result<Value, String>> {
    Some(match cmd {
        "question_board_list" => ops.question_board_list().await,
        "question_board_answer" => match answer_args(args) {
            Ok((id, picked, text)) => ops.question_board_answer(id, picked, text).await,
            Err(error) => Err(error),
        },
        "question_board_close" => match require_json::<i64>(args, "id") {
            Ok(id) => ops.question_board_close(id).await,
            Err(error) => Err(error),
        },
        "question_board_reopen" => match require_json::<i64>(args, "id") {
            Ok(id) => ops.question_board_reopen(id).await,
            Err(error) => Err(error),
        },
        "question_board_set_room_hidden" => match (
            require_json::<String>(args, "roomKey"),
            require_json::<bool>(args, "hidden"),
        ) {
            (Ok(key), Ok(hidden)) => ops.question_board_set_room_hidden(key, hidden).await,
            (Err(error), _) | (_, Err(error)) => Err(error),
        },
        "question_board_status" => ops.question_board_status().await,
        "question_board_view_changed" => {
            match (require_str(args, "project"), require_str(args, "room")) {
                (Ok(project), Ok(room)) => ops.question_board_view_changed(project, room).await,
                (Err(error), _) | (_, Err(error)) => Err(error),
            }
        }
        _ => return None,
    })
}

fn answer_args(args: &Value) -> Result<(i64, Vec<String>, String), String> {
    let id = require_json::<i64>(args, "id")?;
    let picked = require_json::<Vec<String>>(args, "picked")?;
    let text = require_str(args, "text")?;
    Ok((id, picked, text))
}

#[cfg(test)]
mod tests;
