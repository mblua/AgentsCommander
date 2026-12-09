//! `question` CLI verb: posts and manages question board entries for the user.
//! Delivered through the outbox like `web-browser`.

use clap::{Args, Subcommand};

use crate::phone::mailbox::question::{
    QUESTION_CLOSE_ACTION, QUESTION_GET_ACTION, QUESTION_POST_ACTION, QUESTION_REPLY_ACTION,
};

use super::web_browser::{request, SessionArgs};

#[derive(Args)]
#[command(after_help = "\
Question board: post a question for the user, then read the answer when AgentsCommander \
notifies your terminal. Only agents in a room replica can use it. --level1 is the first \
explanation (max 5 lines), --level2 more detail (max 10 lines); use real newlines. \
--multiple lets the user pick several options; --blocking marks it as blocking (you still \
end your turn yourself). Only the posting agent may reply, close or get a question.\n\n\
OUTPUT: the daemon's JSON response; rejections and timeouts exit non-zero with the reason \
on stderr.")]
pub struct QuestionArgs {
    #[command(subcommand)]
    pub action: QuestionAction,
}

#[derive(Subcommand)]
pub enum QuestionAction {
    /// Post a new question for the user
    Post {
        #[command(flatten)]
        session: SessionArgs,
        /// The question itself
        #[arg(long, allow_hyphen_values = true)]
        question: String,
        /// First explanation (max 5 lines)
        #[arg(long, allow_hyphen_values = true)]
        level1: String,
        /// More detail (max 10 lines)
        #[arg(long, allow_hyphen_values = true)]
        level2: String,
        /// One answer option; repeat 2 to 8 times
        #[arg(long = "option", allow_hyphen_values = true)]
        options: Vec<String>,
        /// Let the user pick several options
        #[arg(long)]
        multiple: bool,
        /// Mark the question as blocking
        #[arg(long)]
        blocking: bool,
    },
    /// Add a reply from the posting agent to a question
    Reply {
        #[command(flatten)]
        session: SessionArgs,
        /// Question id
        #[arg(long)]
        id: i64,
        /// Reply text
        #[arg(long, allow_hyphen_values = true)]
        text: String,
    },
    /// Close a question
    Close {
        #[command(flatten)]
        session: SessionArgs,
        /// Question id
        #[arg(long)]
        id: i64,
    },
    /// Print a question with its answer
    Get {
        #[command(flatten)]
        session: SessionArgs,
        /// Question id
        #[arg(long)]
        id: i64,
    },
}

fn build(action: QuestionAction) -> Result<(SessionArgs, &'static str, String), String> {
    let (session, action, body) = match action {
        QuestionAction::Post {
            session,
            question,
            level1,
            level2,
            options,
            multiple,
            blocking,
        } => {
            if !(2..=8).contains(&options.len()) {
                return Err("question post needs 2 to 8 --option values".to_string());
            }
            let body = serde_json::json!({
                "question": question,
                "level1": level1,
                "level2": level2,
                "options": options,
                "multiple": multiple,
                "blocking": blocking,
            });
            (session, QUESTION_POST_ACTION, body)
        }
        QuestionAction::Reply { session, id, text } => {
            let body = serde_json::json!({ "id": id, "text": text });
            (session, QUESTION_REPLY_ACTION, body)
        }
        QuestionAction::Close { session, id } => (
            session,
            QUESTION_CLOSE_ACTION,
            serde_json::json!({ "id": id }),
        ),
        QuestionAction::Get { session, id } => (
            session,
            QUESTION_GET_ACTION,
            serde_json::json!({ "id": id }),
        ),
    };
    Ok((session, action, body.to_string()))
}

pub fn execute(args: QuestionArgs) -> i32 {
    let (session, action, body) = match build(args.action) {
        Ok(parts) => parts,
        Err(e) => {
            eprintln!("Error: {e}");
            return 1;
        }
    };
    match request(session, action, body) {
        Ok(response) => {
            crate::cli_println!("{}", response.trim());
            0
        }
        Err((code, message)) => {
            eprintln!("Error: {message}");
            code
        }
    }
}

#[cfg(test)]
mod tests;
