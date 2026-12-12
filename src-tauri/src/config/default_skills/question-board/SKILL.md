---
name: question-board
description: Ask the user through the AgentsCommander question board. Load before you ask the user a question, a choice or a confirmation that your work depends on, when you run in a room replica.
---

# Question board

When you need the user to answer or decide something, post it on the question board. The user
sees every open question on one page and answers there. AgentsCommander then writes a short
notice into your terminal. Only agents in a room replica can use the board.

## Post

    "$AGENTSCOMMANDER_BINARY_PATH" question post --token "$AGENTSCOMMANDER_TOKEN" \
      --root "$AGENTSCOMMANDER_ROOT" --question "<one line>" \
      --level1 "<short explanation, max 5 lines>" --level2 "<detail, max 10 lines>" \
      --option "<first>" --option "<second>" [--multiple] [--blocking]

- Give 2 to 8 options. Add `--multiple` if the user may pick several.
- Add `--blocking` if you cannot go on without the answer.
- The output is JSON with the question `id`. Keep it in your context: the notice that brings
  the answer names the same id.

## Wait

After a blocking question, end your turn. Do not poll. After a non-blocking question, continue
with other work. "Blocking" is only a mark: AgentsCommander never stops you; you stop yourself.
If your session is closed when the user answers, AgentsCommander starts it to deliver the answer.

## Read the answer

The notice names the question number. Then:

    "$AGENTSCOMMANDER_BINARY_PATH" question get --id <N> --token "$AGENTSCOMMANDER_TOKEN" \
      --root "$AGENTSCOMMANDER_ROOT"

- Need more from the user: `question reply --id <N> --text "<text>"` (same token and root).
- Done: `question close --id <N>`.
- If the notice says the user closed the question (closed-by-user), no reply is needed.
- A user close never starts your session. If your session was closed at that time, you get no
  notice; run `question get --id <N>` to see the state when you need it.
