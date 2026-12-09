// Question board page (#5886): one question card. Agent text only as text nodes.
import { For, Show, type Component } from "solid-js";
import type { QuestionMessage, QuestionView } from "../shared/question-board";
import { localStamp, relativeTime } from "./board";

/** Per-card UI state; refreshes never touch it. */
export interface CardUi {
  open: boolean;
  level1: boolean;
  level2: boolean;
  picks: string[];
  draft: string;
  formOpen: boolean;
  menu: boolean;
  error: string | null;
}

export const emptyCardUi = (): CardUi => ({
  open: false,
  level1: false,
  level2: false,
  picks: [],
  draft: "",
  formOpen: false,
  menu: false,
  error: null,
});

export interface QuestionCardProps {
  q: QuestionView;
  ui: CardUi;
  patch: (p: Partial<CardUi>) => void;
  onToggle: () => void;
  onSend: () => void;
  onClose: () => void;
  onReopen: () => void;
}

function stateLabel(q: QuestionView): string {
  if (q.state === "open") return "OPEN";
  return q.state === "closed-by-user" ? "CLOSED · closed-by-user" : "CLOSED";
}

function closedLine(q: QuestionView): string {
  const who = q.state === "closed-by-user" ? "Closed by you (closed-by-user)" : `Closed by ${q.agent}`;
  return `${who} · ${q.closedAt ? localStamp(q.closedAt) : ""}`;
}

const timeOf = (iso: string): string => localStamp(iso).slice(11);

const Message: Component<{ m: QuestionMessage; agent: string }> = (props) => (
  <div class={`qb-msg qb-msg-${props.m.author}`}>
    <Show when={props.m.author !== "system"}>
      <div class="qb-msg-who">
        {(props.m.author === "agent" ? props.agent : "You") + " · " + timeOf(props.m.createdAt)}
      </div>
    </Show>
    <Show when={props.m.picked.length > 0}>
      <div class="qb-msg-picked">{"Chosen: " + props.m.picked.join(" | ")}</div>
    </Show>
    {props.m.text}
  </div>
);

const QuestionCard: Component<QuestionCardProps> = (props) => {
  const isOpen = () => props.q.state === "open";
  const canSend = () => props.ui.picks.length > 0 || props.ui.draft.trim() !== "";

  const pick = (option: string, input: HTMLInputElement) => {
    const picks = props.ui.picks;
    if (props.q.multiple) {
      props.patch({
        picks: picks.includes(option) ? picks.filter((p) => p !== option) : [...picks, option],
      });
    } else if (picks[0] === option) {
      input.checked = false; // a chosen radio is unchosen by clicking it again
      props.patch({ picks: [] });
    } else {
      props.patch({ picks: [option] });
    }
  };

  const header = (
    <div
      class="qb-head"
      classList={{ "qb-head-open": props.ui.open }}
      title={props.ui.open ? "Click to collapse" : "Click to expand"}
      onClick={() => props.onToggle()}
    >
      <span class="qb-chevron">{props.ui.open ? "▾" : "▸"}</span>
      <div class="qb-head-text">
        <div class="qb-title">{props.q.question}</div>
        <div class="qb-meta">
          <span>{props.q.agent}</span>
          <Show when={props.q.room}>
            <span>·</span>
            <span>{props.q.room}</span>
          </Show>
          <span>·</span>
          <span title={props.q.createdAt}>
            {`${localStamp(props.q.createdAt)} (${relativeTime(props.q.createdAt, Date.now())})`}
          </span>
          <Show when={isOpen() && props.q.blocking}>
            <span class="qb-chip qb-chip-blocking">Blocking</span>
          </Show>
          <span class="qb-chip" classList={{ "qb-chip-open": isOpen() }}>
            {stateLabel(props.q)}
          </span>
          <Show when={isOpen()}>
            <span class="qb-chip" classList={{ "qb-chip-your-turn": props.q.turn === "user" }}>
              {props.q.turn === "user" ? "Waiting for you" : "Waiting for the agent"}
            </span>
          </Show>
        </div>
      </div>
      <div class="qb-dots">
        <button
          type="button"
          class="qb-dots-button"
          title="More actions"
          aria-label="More actions"
          aria-expanded={props.ui.menu}
          onClick={(e) => {
            e.stopPropagation();
            props.patch({ menu: !props.ui.menu });
          }}
        >
          ⋯
        </button>
        <Show when={props.ui.menu}>
          <div class="qb-menu" role="menu">
            <button
              type="button"
              role="menuitem"
              onClick={(e) => {
                e.stopPropagation();
                if (isOpen()) props.onClose();
                else props.onReopen();
              }}
            >
              {isOpen() ? "Mark as closed (closed-by-user)" : "Reopen question"}
            </button>
          </div>
        </Show>
      </div>
    </div>
  );

  const form = (
    <>
      <div class="qb-kind">{props.q.multiple ? "You can choose several" : "Choose one option"}</div>
      <div class="qb-options">
        <For each={props.q.options}>
          {(option) => (
            <label>
              <input
                type={props.q.multiple ? "checkbox" : "radio"}
                name={`qb-${props.q.id}`}
                checked={props.ui.picks.includes(option)}
                onClick={(e) => pick(option, e.currentTarget)}
              />
              <span>{option}</span>
            </label>
          )}
        </For>
      </div>
      <div class="qb-answer">
        <textarea
          placeholder="Write an answer or a counter-question..."
          value={props.ui.draft}
          onInput={(e) => props.patch({ draft: e.currentTarget.value })}
        />
        <button type="button" class="qb-send" disabled={!canSend()} onClick={() => props.onSend()}>
          Send
        </button>
      </div>
    </>
  );

  return (
    <article
      class="qb-card"
      classList={{
        "qb-card-blocking": isOpen() && props.q.blocking,
        "qb-card-waiting": !props.ui.open && isOpen() && props.q.turn === "agent",
      }}
      data-question-id={props.q.id}
    >
      {header}
      <Show when={props.ui.open}>
        <div class="qb-body">
          <div class="qb-level">
            <button
              type="button"
              onClick={() => props.patch({ level1: !props.ui.level1, level2: false })}
            >
              {(props.ui.level1 ? "▾ " : "▸ ") + "Explanation (5 lines)"}
            </button>
            <Show when={props.ui.level1}>
              <div class="qb-level-text">{props.q.level1}</div>
            </Show>
          </div>
          <Show when={props.ui.level1}>
            <div class="qb-level">
              <button type="button" onClick={() => props.patch({ level2: !props.ui.level2 })}>
                {(props.ui.level2 ? "▾ " : "▸ ") + "More detail (10 more lines)"}
              </button>
              <Show when={props.ui.level2}>
                <div class="qb-level-text">{props.q.level2}</div>
              </Show>
            </div>
          </Show>
          <Show when={props.q.messages.length > 0}>
            <div class="qb-thread">
              <For each={props.q.messages}>{(m) => <Message m={m} agent={props.q.agent} />}</For>
            </div>
          </Show>
          <Show when={props.ui.formOpen} fallback={
            <Show when={!isOpen()}>
              <div class="qb-closed-line">{closedLine(props.q)}</div>
            </Show>
          }>
            {form}
          </Show>
        </div>
      </Show>
      <Show when={props.ui.error}>
        <div class="qb-card-error" role="alert">{props.ui.error}</div>
      </Show>
    </article>
  );
};

export default QuestionCard;
