//! Web command dispatch for the room-stops list: `room_stops_list` and `room_stops_mark`.
//! `dispatch_room_stops_command` returns `None` for commands it does not own, and
//! `room_stops_settle` is one of them: only the desktop confirms stops. From its parent it
//! names only `super::args`, like `question_board_dispatch`.

use std::future::Future;
use std::pin::Pin;

use serde_json::Value;

use super::args::{require_json, require_str};

/// The future every room-stops operation returns.
pub(crate) type BoxResult<'a> = Pin<Box<dyn Future<Output = Result<Value, String>> + Send + 'a>>;

/// Room-stops operations a browser client may call; the desktop app implements them.
pub(crate) trait RoomStopsOperations: Send + Sync {
    fn room_stops_list(&self) -> BoxResult<'_>;
    /// `mark` is what the browser sent: the implementation reads it and refuses an unknown one.
    fn room_stops_mark(&self, path: String, mark: Value) -> BoxResult<'_>;
}

pub(super) async fn dispatch_room_stops_command<O: RoomStopsOperations + ?Sized>(
    ops: &O,
    cmd: &str,
    args: &Value,
) -> Option<Result<Value, String>> {
    Some(match cmd {
        "room_stops_list" => ops.room_stops_list().await,
        "room_stops_mark" => match (
            require_str(args, "path"),
            require_json::<Value>(args, "mark"),
        ) {
            (Ok(path), Ok(mark)) => ops.room_stops_mark(path, mark).await,
            (Err(error), _) | (_, Err(error)) => Err(error),
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
