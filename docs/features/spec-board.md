# Spec Board

For developers who keep a spec next to the code and want a coding agent to edit it. After this page you can open a Spec Board on a Markdown file and hand the file to an agent without leaving the board.

The Spec Board is a separate AC window holding one Markdown file in a plain text editor. It saves to a real file in your repo, snapshots your edits as you go, and notices when something else changes the file underneath you.

## What a Spec Board is

A Spec Board is one document, backed by one file on disk, open in its own window. The document holds the file's text and the state AC needs to protect your work: whether it has unsaved changes, whether the file on disk has moved ahead of you, and its snapshot history.

The file is a Markdown file (`.md`). The board does not render it, and it accepts any content, including Mermaid code blocks.

Earlier versions also opened `.mmd` and `.mermaid` files and drew the diagram. The board no longer opens or saves those files: the dialogs do not offer them, and typing such a name shows `Spec board supports only .md files`. Your files are not changed. To keep editing a diagram here, copy its text into a `.md` file.

Because the board is a window rather than a panel, it survives independently of the sidebar: opening a board does not take over the main window, and closing the board does not touch your sessions.

## Turning it on

The Spec Board is **off by default**. Set `specBoardEnabled` to `true` in `settings.30.instance.no-git.json` and the Spec Board button appears in the sidebar toolbar; that button is what opens the window.

`specBoardEnabled` is a manual-only field. Edit it while AC is closed, or reload settings before you use any Settings save path, otherwise the next in-memory save can clobber your change.

One caveat worth knowing: the key controls the toolbar entry point only. It is not an access-control or a security boundary, and the backend Spec Board commands stay callable whatever it is set to.

## The editing window

The toolbar sits across the top of the board:

| Button | What it does |
|---|---|
| `New` | Starts a new document. The board closes the previous one for you. |
| `Open` | Opens a file picker and loads the file you choose. |
| `Save` | Writes the current text to the document's file. With no path yet, it asks where to save. The dialog starts in the `specs` folder of the repository and suggests `untitled.md`. It is disabled while a saved document has no unsaved changes. |
| `Save As` | Always asks for a destination and saves there. |
| `Ask Agent` | Opens the panel described below. Disabled until the document has a path. |

When Open, Save or Save As fails, the board shows the reason in its top right corner. The message goes away when the text changes, when you create, open or save a document, or when you send a request to an agent.

## Snapshots

The board snapshots your work as you edit, without you asking. An edit schedules a snapshot 750 milliseconds later, and the snapshot is skipped if the content is identical to the last one taken, so holding a key down does not fill the history with duplicates.

Each snapshot records an id, a label, when it was created, what produced it, the full text, and a hash of the content. Snapshots live in a per-document folder under `.ac/spec-board/snapshots` in the repository, not inside the file you are editing. Earlier versions kept them in `.ac/mermaids`. AC no longer reads that folder; you can delete it if you do not need that old history. Do not confuse it with `specs/mermaids`, where the save dialog used to start: that folder holds your own files. AC leaves them there, and you can still open its `.md` files.

The window cannot list or restore snapshots. Each snapshot is a JSON file in its document's snapshot folder, with the full text in the `content` field.

## Conflicts and unsaved work

Two dialogs protect the file, and each says exactly what it is protecting.

**Something else changed the file.** The board watches the file it has open. When the file changes underneath you, a banner appears reading `File changed externally.` with three buttons:

- `Apply External` takes what is now on disk and replaces what is in the board.
- `Keep Mine` keeps your text and leaves the file on disk alone until you save.
- `Save As` writes your text somewhere else, so neither version is lost.

This is the banner you get when a coding agent edits the file you asked it to edit. Reaching for `Apply External` is the normal answer there.

**You are closing with unsaved changes.** The board asks `You have unsaved changes. Do you want to save before closing?` with `Save`, `Discard` and `Cancel`. `Cancel` returns you to the board and closes nothing.

## Asking an agent about the spec

`Ask Agent` sends the file to a running session instead of pasting the text into a terminal by hand.

The panel opens with the heading `Ask Agent`, a session picker starting on `Select a session...`, and an instruction box with the placeholder `Instructions...`. Choose the session, describe the change, and press `Send`.

What AC sends is a prompt naming the file's absolute path, your request, and an instruction to save the file when done. The board watches that file, so the text updates when the agent saves.

`Ask Agent` stays disabled until the document has a path. An agent cannot edit a file that does not exist yet, so save the board first.

## Settings

| Key | What it controls |
|---|---|
| `specBoardEnabled` | Whether the Spec Board button appears in the sidebar toolbar. `false` by default. It gates the entry point only, not the backend commands. |

See [Settings reference](../reference/settings.md#window--ui) for the group this key belongs to and for how manual-only fields behave.

## Troubleshooting

**"There is no Spec Board button in the toolbar."** `specBoardEnabled` is `false`, which is the default. Set it to `true` while AC is closed. If you edited it while AC was running, the next in-memory save may have written the old value back.

**"The board says `Spec board supports only .md files`."** The file you chose, or the file its link points to, ends in something else. Use a name that ends in `.md`.

**"`Ask Agent` is greyed out."** The document has no path yet. Save it, then the button enables.

**"An operation failed with `Spec board document not found: <id>`."** The board is acting on a document the backend has already closed, which happens if the window was reopened behind the operation. Open the file again and retry.

## See also

- [App windows](app-windows.md) - the other windows AC opens beside the main one
- [Settings reference](../reference/settings.md#window--ui) - `specBoardEnabled` and its neighbours
- [Concepts](../concepts.md) - sessions, rooms, and the vocabulary this page uses
