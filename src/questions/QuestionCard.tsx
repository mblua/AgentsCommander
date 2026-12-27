// Question board page (#5886): one question card. Agent text only as text nodes.
import { For, Show, type Component } from "solid-js";
import type { QuestionMessage, QuestionView } from "../shared/question-board";
import { localStamp, relativeTime } from "./board";
import LinkedText from "./LinkedText";

/** Per-card UI state; refreshes never touch it. */
export interface CardUi {
  open: boolean;
  level2: boolean;
  picks: string[];
  draft: string;
  formOpen: boolean;
  menu: boolean;
  error: string | null;
}

export const emptyCardUi = (): CardUi => ({
  open: false,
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
  hidden: boolean;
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
  const who = q.state === "closed-by-user"
    ? "Closed by you (closed-by-user)" : `Closed by ${q.agent}`;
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
      <div class="qb-msg-picked">
        <LinkedText text={"Chosen: " + props.m.picked.join(" | ")} />
      </div>
    </Show>
    <LinkedText text={props.m.text} />
  </div>
);

const QuestionAction: Component<{
  questionId: number;
  name: "actions" | "state" | "send" | "level2";
  text: string;
  class?: string;
  title?: string;
  expanded?: boolean;
  role?: "menuitem";
  disabled?: boolean;
  testid?: string;
  onClick: (e: MouseEvent) => void;
}> = (props) => {
  const id = () => `qb-${props.questionId}-${props.name}`;
  const labelId = () => `${id()}-label`;

  return (
    <span class="qb-action">
      <button
        type="button"
        id={id()}
        class={props.class}
        title={props.title}
        aria-label={props.title}
        aria-labelledby={props.title ? undefined : labelId()}
        aria-expanded={props.expanded}
        role={props.role}
        disabled={props.disabled}
        onClick={props.onClick}
      />
      <label
        class="qb-action-label"
        data-ac-testid={props.testid}
        data-ac-state={props.disabled ? "disabled" : undefined}
        id={labelId()}
        for={id()}
        on:click={(e) => e.stopPropagation()}
      >
        {props.text}
      </label>
    </span>
  );
};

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
      data-ac-testid={`questions.card.${props.q.id}.header`}
      classList={{ "qb-head-open": props.ui.open }}
      title={props.ui.open ? "Click to collapse" : "Click to expand"}
      onClick={() => props.onToggle()}
    >
      <span class="qb-chevron">{props.ui.open ? "▾" : "▸"}</span>
      <div class="qb-head-text">
        <div class="qb-title"><LinkedText text={props.q.question} /></div>
        <div class="qb-meta">
          <strong>#{props.q.id}</strong>
          <span>{props.q.project}</span>
          <span>·</span>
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
        <QuestionAction
          questionId={props.q.id}
          name="actions"
          testid={`questions.card.${props.q.id}.actions`}
          class="qb-dots-button"
          title="More actions"
          expanded={props.ui.menu}
          text="⋯"
          onClick={(e) => {
            e.stopPropagation();
            props.patch({ menu: !props.ui.menu });
          }}
        />
        <Show when={props.ui.menu}>
          <div
            data-ac-testid={`questions.card.${props.q.id}.menu`}
            class="qb-menu" role="menu">
            <QuestionAction
              questionId={props.q.id}
              name="state"
              testid={`questions.card.${props.q.id}.menu.state`}
              role="menuitem"
              text={isOpen() ? "Mark as closed (closed-by-user)" : "Reopen question"}
              onClick={(e) => {
                e.stopPropagation();
                if (isOpen()) props.onClose();
                else props.onReopen();
              }}
            />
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
          {(option, i) => (
            <label data-ac-testid={`questions.card.${props.q.id}.option.${i()}`}>
              <input
                type={props.q.multiple ? "checkbox" : "radio"}
                name={`qb-${props.q.id}`}
                checked={props.ui.picks.includes(option)}
                onClick={(e) => pick(option, e.currentTarget)}
              />
              <span><LinkedText text={option} /></span>
            </label>
          )}
        </For>
      </div>
      <div class="qb-answer">
        <div class="qb-composer">
          <textarea
            data-ac-testid={`questions.card.${props.q.id}.answer`}
            aria-describedby={`qb-hint-${props.q.id}`}
            placeholder="Write an answer or a counter-question..."
            value={props.ui.draft}
            onInput={(e) => props.patch({ draft: e.currentTarget.value })}
            onKeyDown={(e) => {
              if (e.key !== "Enter" || e.shiftKey || e.ctrlKey || e.altKey ||
                  e.metaKey || e.isComposing || !canSend()) return;
              e.preventDefault();
              if (!e.repeat) props.onSend();
            }}
          />
          <div class="qb-hint" id={`qb-hint-${props.q.id}`}>
            Enter to send · Shift+Enter for new line
          </div>
        </div>
        <QuestionAction
          questionId={props.q.id}
          name="send"
          testid={`questions.card.${props.q.id}.send`}
          class="qb-send"
          text="Send"
          disabled={!canSend()}
          onClick={() => props.onSend()}
        />
      </div>
    </>
  );

  return (
    <article
      class="qb-card"
      data-ac-testid={`questions.card.${props.q.id}`}
      classList={{
        "qb-card-blocking": isOpen() && props.q.blocking,
        "qb-card-waiting": !props.ui.open && isOpen() && props.q.turn === "agent",
      }}
      hidden={props.hidden}
      data-question-id={props.q.id}
    >
      {header}
      <Show when={props.ui.open}>
        <div class="qb-body">
          <div class="qb-level">
            <strong>Explanation (5 lines)</strong>
            <div
              data-ac-testid={`questions.card.${props.q.id}.level1.text`}
              class="qb-level-text"><LinkedText text={props.q.level1} /></div>
          </div>
          <div class="qb-level">
            <QuestionAction
              questionId={props.q.id}
              name="level2"
              testid={`questions.card.${props.q.id}.level2`}
              text={(props.ui.level2 ? "▾ " : "▸ ") + "More detail (10 more lines)"}
              expanded={props.ui.level2}
              onClick={() => props.patch({ level2: !props.ui.level2 })}
            />
            <Show when={props.ui.level2}>
              <div
                data-ac-testid={`questions.card.${props.q.id}.level2.text`}
                class="qb-level-text"><LinkedText text={props.q.level2} /></div>
            </Show>
          </div>
          <Show when={props.q.messages.length > 0}>
            <div class="qb-thread">
              <For each={props.q.messages}>{(m) => <Message m={m} agent={props.q.agent} />}</For>
            </div>
          </Show>
          <Show when={props.ui.formOpen} fallback={
            <Show when={!isOpen()}>
              <div
                data-ac-testid={`questions.card.${props.q.id}.closedLine`}
                class="qb-closed-line">{closedLine(props.q)}</div>
            </Show>
          }>
            {form}
          </Show>
        </div>
      </Show>
      <Show when={props.ui.error}>
        <div
          data-ac-testid={`questions.card.${props.q.id}.error`}
          class="qb-card-error" role="alert">{props.ui.error}</div>
      </Show>
    </article>
  );
};

export default QuestionCard;
