// One entry of the `Updates` list. Draws what it receives; the list decides what each press does.
import { Show, type Component } from "solid-js";
import type { projectColorStyle } from "../../shared/project-color";
import type { RoomStopEntry } from "../../shared/room-stops";
import type { UpdateText } from "../update-entry";

interface UpdateEntryProps {
  text: UpdateText;
  entry: RoomStopEntry;
  projectName: string;
  /** Undefined draws the project as a plain chip. */
  projectStyle: ReturnType<typeof projectColorStyle>;
  roomName: string;
  /** The terminal button does nothing: the room is opening or the sessions are not loaded. */
  terminalBlocked: boolean;
  onPress: () => void;
  onDismissOrRestore: () => void;
  onOpenTerminal: () => void;
  onOpenBoard: () => void;
}

const UpdateEntry: Component<UpdateEntryProps> = (props) => {
  const front = () => props.text.terminalButton.showing;
  const terminalDisabled = () => front() || props.terminalBlocked;
  const dot = () => {
    if (props.text.state === "closed" || props.text.state === "closed-working") return "offline";
    return props.entry.opened || front() ? "waiting" : "pending";
  };

  return (
    <div
      class="update-entry"
      classList={{ front: front(), dimmed: props.entry.opened && !props.entry.dismissed }}
      role="group"
      aria-label={props.text.title}
      data-ac-testid={`updates.entry.${props.roomName}`}
    >
      <button
        type="button"
        class="update-entry-main"
        data-ac-testid={`updates.entry.${props.roomName}.main`}
        onClick={() => props.onPress()}
      >
        <span class={`session-item-status ${dot()}`} aria-hidden="true" />
        <span class="update-entry-info">
          <span class="update-entry-chips">
            <Show
              when={props.text.label}
              fallback={<span class={`update-state ${props.text.state}`}>{props.text.time}</span>}
            >
              {(label) => (
                <>
                  <span class={`update-state ${props.text.state}`}>{label()}</span>
                  <span class="update-time">{props.text.time}</span>
                </>
              )}
            </Show>
            <Show when={props.entry.opened}>
              <span class="update-opened-mark">✓ Opened</span>
            </Show>
          </span>
          <span class="update-entry-title">{props.text.title}</span>
          <span class="update-entry-summary">{props.text.summary}</span>
          <span class="update-entry-chips">
            <span class="ac-discovery-badge team" style={props.projectStyle}>
              {props.projectName}
            </span>
            <span class="ac-discovery-badge team">{props.roomName}</span>
          </span>
        </span>
      </button>
      <div class="update-entry-actions">
        <button
          type="button"
          class="update-action"
          data-ac-testid={`updates.entry.${props.roomName}.dismiss`}
          onClick={() => props.onDismissOrRestore()}
        >
          {props.text.dismissButton}
        </button>
        <button
          type="button"
          class="update-action"
          classList={{ showing: front() }}
          aria-disabled={terminalDisabled()}
          data-ac-testid={`updates.entry.${props.roomName}.terminal`}
          onClick={() => { if (!terminalDisabled()) props.onOpenTerminal(); }}
        >
          {props.text.terminalButton.text}
        </button>
        <Show when={props.text.boardButton}>
          {(board) => (
            <button
              type="button"
              class="update-action"
              classList={{ showing: board().showing, questions: !board().showing }}
              aria-disabled={board().showing}
              title={board().showing
                ? "The question board is showing this room"
                : "Open the question board focused on this room"}
              data-ac-testid={`updates.entry.${props.roomName}.board`}
              onClick={() => { if (!board().showing) props.onOpenBoard(); }}
            >
              {board().text}
            </button>
          )}
        </Show>
      </div>
    </div>
  );
};

export default UpdateEntry;
