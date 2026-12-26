// @vitest-environment jsdom
import { render } from "solid-js/web";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FakeTransport } from "../../shared/testing/fake-transport";
import { __setTransportForTests } from "../../shared/ipc";
import { toastStore } from "../../shared/stores/toasts";
import type { UnlistenFn } from "../../shared/transport";
import { resetAgentUpdateForTests, wireAgentUpdateListeners } from "../agent-update";
import AgentUpdateOverlay from "./AgentUpdateOverlay";
import {
  PROMPT,
  byTestId,
  changed,
  cancelled,
  click,
  failed,
  node,
  ok,
  query,
  ref,
  setAgentUpdateStore,
  settle,
  status,
  store,
  unchanged,
} from "./AgentUpdateOverlay.testkit";

describe("AgentUpdateOverlay cancellation controls", () => {
  let fake: FakeTransport;
  let restore: () => void;
  let dispose: (() => void) | null = null;
  let unlisteners: UnlistenFn[] = [];
  let errorSpy: ReturnType<typeof vi.spyOn>;

  function mount(): void {
    const root = document.createElement("div");
    document.body.appendChild(root);
    dispose = render(() => <AgentUpdateOverlay />, root);
  }

  const PASS_NODES = () => [node("a", "A"), node("b", "B"), node("c", "C")];

  /**
   * A pass with three nonterminal rows: running `a`, verifying `b`, pending `c`.
   * It registers NO `get_agent_update_status` handler, so each test decides whether the
   * post-response hydration resolves (`resolveHydration`) or rejects.
   */
  function seedPass(): void {
    setAgentUpdateStore({
      inProgress: true,
      nodes: PASS_NODES(),
      running: [ref("a", "A")],
      verifying: [ref("b", "B")],
    });
  }

  /** The snapshot the backend would really return mid-pass: the same node set. */
  function resolveHydration(): void {
    fake.resolve(
      "get_agent_update_status",
      status({ inProgress: true, nodes: PASS_NODES(), running: [ref("a", "A")], verifying: [ref("b", "B")] })
    );
  }

  function cancelButtons(): HTMLButtonElement[] {
    return Array.from(
      document.querySelectorAll<HTMLButtonElement>('[data-ac-testid$=".cancel"][data-ac-cancel="row"]')
    );
  }

  function keydownOn(element: HTMLElement, key: "Enter" | "Escape" | " "): KeyboardEvent {
    const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
    element.dispatchEvent(event);
    return event;
  }

  beforeEach(() => {
    fake = new FakeTransport();
    restore = __setTransportForTests(fake);
    toastStore.clear();
    resetAgentUpdateForTests();
    errorSpy = vi.spyOn(console, "error").mockImplementation(() => {});
    mount();
  });

  afterEach(() => {
    dispose?.();
    dispose = null;
    for (const unlisten of unlisteners.splice(0)) unlisten();
    unlisteners = [];
    toastStore.clear();
    resetAgentUpdateForTests();
    document.body.replaceChildren();
    restore();
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  // -------------------------------------------------------------------------
  // presence, accessible names and stable ids
  // -------------------------------------------------------------------------

  it("shows one row control per nonterminal row, verifying included, and none for a terminal row", () => {
    setAgentUpdateStore({
      inProgress: true,
      nodes: [node("a", "A"), node("b", "B"), node("c", "C"), node("d", "D")],
      running: [ref("a", "A")],
      verifying: [ref("b", "B")],
      results: [ok("d", "D")],
    });
    // pending c, running a, verifying b -> three controls; terminal d -> none
    expect(cancelButtons().map((button) => button.dataset.acTestid)).toEqual([
      "agent-update.node.a.cancel",
      "agent-update.node.b.cancel",
      "agent-update.node.c.cancel",
    ]);
    expect(query("agent-update.node.d.cancel")).toBeNull();

    // the verifying row shows the exact word and is still cancellable
    expect(byTestId("agent-update.node.b.state").textContent).toBe("Verifying...");
    expect(byTestId<HTMLButtonElement>("agent-update.node.b.cancel").disabled).toBe(false);

    // accessible names, type and the batch control's name
    expect(byTestId("agent-update.node.a.cancel").getAttribute("aria-label")).toBe("Cancel A update");
    expect(byTestId("agent-update.node.b.cancel").getAttribute("aria-label")).toBe("Cancel B update");
    for (const button of cancelButtons()) expect(button.getAttribute("type")).toBe("button");
    const batch = byTestId<HTMLButtonElement>("agent-update.cancel-all");
    expect(batch.getAttribute("aria-label")).toBe("Cancel all coding agent updates");
    expect(batch.getAttribute("type")).toBe("button");
    expect(batch.textContent).toBe("Cancel all");
    expect(batch.disabled).toBe(false);
  });

  it("a verifying-only remainder still leaves the batch control visible and actionable", () => {
    setAgentUpdateStore({
      inProgress: true,
      nodes: [node("a", "A"), node("b", "B")],
      verifying: [ref("b", "B")],
      results: [ok("a", "A")],
    });
    const batch = byTestId<HTMLButtonElement>("agent-update.cancel-all");
    expect(batch.disabled).toBe(false);
    expect(cancelButtons().map((button) => button.dataset.acTestid)).toEqual([
      "agent-update.node.b.cancel",
    ]);

    // once every row is terminal the batch control is gone
    setAgentUpdateStore({ verifying: [], results: [ok("a", "A"), cancelled("b", "B")] });
    expect(query("agent-update.cancel-all")).toBeNull();
    expect(cancelButtons()).toHaveLength(0);
  });

  it("every pre-existing stable test id is still queryable", () => {
    setAgentUpdateStore({
      inProgress: true,
      prompt: PROMPT,
      nodes: [node("a", "A"), node("b", "B")],
      running: [ref("a", "A")],
      results: [ok("b", "B")],
    });
    for (const id of [
      "agent-update.overlay",
      "agent-update.header",
      "agent-update.title",
      "agent-update.progress",
      "agent-update.progress.text",
      "agent-update.timeline",
      "agent-update.node.a",
      "agent-update.node.a.state",
      "agent-update.node.a.command",
      "agent-update.node.b",
      "agent-update.node.b.detail",
      "agent-update.prompt.yes",
      "agent-update.prompt.no",
    ]) {
      expect(byTestId(id)).toBeTruthy();
    }

    setAgentUpdateStore({ prompt: null, summary: "shown" });
    expect(byTestId("agent-update.done")).toBeTruthy();
    expect(byTestId("agent-update.summary.close")).toBeTruthy();
  });

  it("no rendered string, ARIA label or toast carries a Spanish literal", async () => {
    fake.resolve("agent_update_cancel", { command: "a", disposition: "requested" });
    fake.reject("get_agent_update_status", "boom");
    setAgentUpdateStore({
      inProgress: true,
      prompt: PROMPT,
      nodes: [node("a", "A"), node("b", "B"), node("c", "C")],
      running: [ref("a", "A")],
      verifying: [ref("b", "B")],
      results: [cancelled("c", "C")],
    });
    click("agent-update.node.a.cancel");
    await settle();

    const overlay = byTestId("agent-update.overlay");
    const aria = Array.from(overlay.querySelectorAll("[aria-label]")).map((element) =>
      element.getAttribute("aria-label")
    );
    const rendered = [overlay.textContent ?? "", ...aria, ...toastStore.items.map((item) => item.message)];
    for (const value of rendered) {
      expect(value).not.toMatch(/[áéíóúñ¿¡]/);
      expect(value).not.toMatch(/\b(Sí|Cerrar|Pendiente|Actualizando|completados|Listo|actualizados)\b/);
      expect(value).not.toContain("→");
      expect(value).not.toContain("·");
    }
    expect(aria).toContain("Coding agents completed");
    expect(byTestId("agent-update.timeline").getAttribute("aria-label")).toBe("Coding agent updates");
  });

  it("renders the exact nonterminal and terminal DOM copy of every state", () => {
    setAgentUpdateStore({
      inProgress: true,
      nodes: [node("p", "P"), node("u", "U"), node("v", "V"), node("x", "X"), node("ch", "Ch"), node("un", "Un"), node("k", "K"), node("ca", "Ca"), node("f", "F")],
      running: [ref("u", "U")],
      verifying: [ref("v", "V"), ref("x", "X")],
      cancelRequested: [ref("x", "X")],
      results: [
        changed("ch", "Ch", "1.2.3", "1.2.4"),
        unchanged("un", "Un", "1.2.3"),
        ok("k", "K"),
        cancelled("ca", "Ca"),
        failed("f", "F", "exit code 1"),
      ],
    });
    const stateOf = (command: string) => byTestId(`agent-update.node.${command}.state`).textContent;
    const detailOf = (command: string) => byTestId(`agent-update.node.${command}.detail`).textContent;
    expect(stateOf("p")).toBe("Pending");
    expect(stateOf("u")).toBe("Updating...");
    expect(stateOf("v")).toBe("Verifying...");
    expect(stateOf("x")).toBe("Cancelling...");
    expect(detailOf("ch")).toBe("Ready - 1.2.3 -> 1.2.4");
    expect(detailOf("un")).toBe("1.2.3 (Nothing to update)");
    expect(detailOf("k")).toBe("Update completed - Version could not be verified");
    expect(detailOf("ca")).toBe("Cancelled");
    expect(detailOf("f")).toBe("Failed - exit code 1");
    // the header counts every terminal row as done and only `failed` as failed
    expect(byTestId("agent-update.progress.text").textContent).toBe("5 of 9 completed, 1 failed");
  });

  // -------------------------------------------------------------------------
  // interaction: pointer, Enter, Space; and the prompt's own keys
  // -------------------------------------------------------------------------

  it("a pointer click cancels exactly once and sends no answer", async () => {
    fake.resolve("agent_update_cancel", { command: "a", disposition: "requested" });
    resolveHydration();
    seedPass();
    setAgentUpdateStore("prompt", PROMPT);

    click("agent-update.node.a.cancel");
    await settle();

    expect(fake.callsFor("agent_update_cancel")).toHaveLength(1);
    expect(fake.lastCall("agent_update_cancel")?.args).toEqual({ command: "a" });
    expect(fake.callsFor("agent_update_answer")).toHaveLength(0);
    // the prompt was neither answered nor transiently rendered as No
    expect(store.prompt).toEqual(PROMPT);
    expect(store.closedPrompts).toEqual([]);
    expect(byTestId("agent-update.prompt.no")).toBeTruthy();
  });

  it("Enter on a focused cancel control is NOT captured: the prompt is never answered", async () => {
    fake.resolve("agent_update_cancel", { command: "a", disposition: "requested" });
    resolveHydration();
    seedPass();
    setAgentUpdateStore("prompt", PROMPT);
    const button = byTestId<HTMLButtonElement>("agent-update.node.a.cancel");
    button.focus();

    const event = keydownOn(button, "Enter");
    // the document capture handler stepped aside: it neither prevented the default
    // (which is what activates the button natively) nor answered the prompt
    expect(event.defaultPrevented).toBe(false);
    expect(fake.callsFor("agent_update_answer")).toHaveLength(0);
    expect(store.prompt).toEqual(PROMPT);

    // the native activation the browser performs for that Enter
    button.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
    await settle();
    expect(fake.callsFor("agent_update_cancel")).toHaveLength(1);
    expect(fake.callsFor("agent_update_answer")).toHaveLength(0);
    expect(store.closedPrompts).toEqual([]);
  });

  it("Space is never captured, so a focused control activates natively and answers nothing", async () => {
    fake.resolve("agent_updates_cancel_all", {
      requested: [ref("a", "A")],
      alreadyRequested: [],
      alreadyTerminal: [],
    });
    resolveHydration();
    seedPass();
    setAgentUpdateStore("prompt", PROMPT);
    const batch = byTestId<HTMLButtonElement>("agent-update.cancel-all");
    batch.focus();

    const event = keydownOn(batch, " ");
    expect(event.defaultPrevented).toBe(false);
    expect(fake.callsFor("agent_update_answer")).toHaveLength(0);

    batch.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
    await settle();
    expect(fake.callsFor("agent_updates_cancel_all")).toHaveLength(1);
    expect(fake.callsFor("agent_update_answer")).toHaveLength(0);
    expect(store.prompt).toEqual(PROMPT);
  });

  it("Escape from a focused cancel control still answers No, and prompt-level Enter does too", async () => {
    fake.resolve("agent_update_answer", true);
    seedPass();
    setAgentUpdateStore("prompt", PROMPT);
    const button = byTestId<HTMLButtonElement>("agent-update.node.a.cancel");
    button.focus();

    const escape = keydownOn(button, "Escape");
    expect(escape.defaultPrevented).toBe(true);
    await settle();
    expect(fake.lastCall("agent_update_answer")?.args).toEqual({ command: "claude", enabled: false });
    expect(fake.callsFor("agent_update_cancel")).toHaveLength(0);

    // a prompt-level Enter (not from a cancel control) still answers No
    resetAgentUpdateForTests();
    fake.clearCalls();
    seedPass();
    setAgentUpdateStore("prompt", PROMPT);
    const enter = keydownOn(byTestId("agent-update.prompt.no"), "Enter");
    expect(enter.defaultPrevented).toBe(true);
    await settle();
    expect(fake.lastCall("agent_update_answer")?.args).toEqual({ command: "claude", enabled: false });
    expect(fake.callsFor("agent_update_cancel")).toHaveLength(0);
  });

  // -------------------------------------------------------------------------
  // response folding as the user sees it
  // -------------------------------------------------------------------------

  it("response-before-event keeps the row disabled with no cancellation event at all", async () => {
    fake.resolve("agent_update_cancel", { command: "a", disposition: "requested" });
    resolveHydration();
    seedPass();

    click("agent-update.node.a.cancel");
    await settle();

    // no `agent_update_cancellation_changed` is ever emitted
    const button = byTestId<HTMLButtonElement>("agent-update.node.a.cancel");
    expect(button.disabled).toBe(true);
    expect(byTestId("agent-update.node.a.state").textContent).toBe("Cancelling...");
    // a second click cannot reissue
    click("agent-update.node.a.cancel");
    await settle();
    expect(fake.callsFor("agent_update_cancel")).toHaveLength(1);
  });

  it("an all-alreadyTerminal batch response disables the batch and every row control", async () => {
    resolveHydration();
    fake.resolve("agent_updates_cancel_all", {
      requested: [],
      alreadyRequested: [],
      alreadyTerminal: [ref("a", "A"), ref("b", "B")],
    });
    seedPass();

    click("agent-update.cancel-all");
    await settle();

    expect(store.cancelAllRequested).toBe(true);
    expect(byTestId<HTMLButtonElement>("agent-update.cancel-all").disabled).toBe(true);
    for (const button of cancelButtons()) expect(button.disabled).toBe(true);
    // no result was fabricated: the rows are still nonterminal
    expect(store.results).toEqual([]);
    expect(cancelButtons()).toHaveLength(3);
  });

  it("an accepted row response whose hydration fails keeps the row disabled, toasts nothing and never reissues", async () => {
    fake.resolve("agent_update_cancel", { command: "a", disposition: "already_terminal" });
    fake.reject("get_agent_update_status", "boom");
    seedPass();

    click("agent-update.node.a.cancel");
    await settle();

    expect(byTestId<HTMLButtonElement>("agent-update.node.a.cancel").disabled).toBe(true);
    expect(toastStore.items).toHaveLength(0);
    expect(errorSpy).toHaveBeenCalledTimes(1);
    // no backend text leaked into the DOM
    expect(byTestId("agent-update.overlay").textContent).not.toContain("boom");

    click("agent-update.node.a.cancel");
    await settle();
    expect(fake.callsFor("agent_update_cancel")).toHaveLength(1);
  });

  it("an accepted batch response whose hydration fails keeps everything disabled, toasts nothing and never reissues", async () => {
    fake.resolve("agent_updates_cancel_all", {
      requested: [ref("a", "A")],
      alreadyRequested: [],
      alreadyTerminal: [],
    });
    fake.reject("get_agent_update_status", "boom");
    seedPass();

    click("agent-update.cancel-all");
    await settle();

    expect(byTestId<HTMLButtonElement>("agent-update.cancel-all").disabled).toBe(true);
    for (const button of cancelButtons()) expect(button.disabled).toBe(true);
    expect(toastStore.items).toHaveLength(0);
    expect(errorSpy).toHaveBeenCalledTimes(1);
    expect(byTestId("agent-update.overlay").textContent).not.toContain("boom");

    click("agent-update.cancel-all");
    await settle();
    expect(fake.callsFor("agent_updates_cancel_all")).toHaveLength(1);
  });

  it("a row invoke rejection shows the exact fixed toast, appends no backend text and permits one retry", async () => {
    fake.reject("agent_update_cancel", "transport closed");
    seedPass();

    click("agent-update.node.a.cancel");
    await settle();

    expect(toastStore.items).toHaveLength(1);
    expect(toastStore.items[0].kind).toBe("error");
    expect(toastStore.items[0].message).toBe("Could not cancel the coding agent update.");
    expect(toastStore.items[0].message).not.toContain("transport closed");
    // the row is actionable again
    const button = byTestId<HTMLButtonElement>("agent-update.node.a.cancel");
    expect(button.disabled).toBe(false);
    expect(byTestId("agent-update.node.a.state").textContent).toBe("Updating...");

    fake.resolve("agent_update_cancel", { command: "a", disposition: "requested" });
    resolveHydration();
    click("agent-update.node.a.cancel");
    await settle();
    expect(fake.callsFor("agent_update_cancel")).toHaveLength(2);
    expect(byTestId<HTMLButtonElement>("agent-update.node.a.cancel").disabled).toBe(true);
  });

  it("a batch invoke rejection shows the exact fixed toast and permits one retry", async () => {
    fake.reject("agent_updates_cancel_all", "transport closed");
    seedPass();

    click("agent-update.cancel-all");
    await settle();

    expect(toastStore.items.map((item) => item.message)).toEqual([
      "Could not cancel coding agent updates.",
    ]);
    expect(toastStore.items[0].message).not.toContain("transport closed");
    const batch = byTestId<HTMLButtonElement>("agent-update.cancel-all");
    expect(batch.disabled).toBe(false);
    for (const button of cancelButtons()) expect(button.disabled).toBe(false);

    fake.resolve("agent_updates_cancel_all", {
      requested: [ref("a", "A")],
      alreadyRequested: [],
      alreadyTerminal: [],
    });
    resolveHydration();
    click("agent-update.cancel-all");
    await settle();
    expect(fake.callsFor("agent_updates_cancel_all")).toHaveLength(2);
    expect(byTestId<HTMLButtonElement>("agent-update.cancel-all").disabled).toBe(true);
  });

  it("a successful batch response keeps every row action disabled until terminal settlement", async () => {
    resolveHydration();
    fake.resolve("agent_updates_cancel_all", {
      requested: [ref("a", "A")],
      alreadyRequested: [],
      alreadyTerminal: [],
    });
    seedPass();

    click("agent-update.cancel-all");
    await settle();
    for (const button of cancelButtons()) expect(button.disabled).toBe(true);

    // a row that settles simply loses its control; the others stay disabled
    setAgentUpdateStore({ running: [], results: [cancelled("a", "A")] });
    expect(query("agent-update.node.a.cancel")).toBeNull();
    for (const button of cancelButtons()) expect(button.disabled).toBe(true);
  });

  it("a remount re-renders the row and batch controls already disabled by the store latches", async () => {
    resolveHydration();
    fake.resolve("agent_updates_cancel_all", {
      requested: [ref("a", "A")],
      alreadyRequested: [],
      alreadyTerminal: [],
    });
    fake.resolve("agent_update_cancel", { command: "b", disposition: "already_terminal" });
    seedPass();

    click("agent-update.node.b.cancel");
    click("agent-update.cancel-all");
    await settle();

    // the surface goes away and comes back; the shared store carries both latches
    dispose?.();
    dispose = null;
    document.body.replaceChildren();
    mount();

    expect(byTestId<HTMLButtonElement>("agent-update.cancel-all").disabled).toBe(true);
    expect(byTestId<HTMLButtonElement>("agent-update.node.b.cancel").disabled).toBe(true);
    expect(byTestId("agent-update.node.b.state").textContent).toBe("Cancelling...");
    for (const button of cancelButtons()) expect(button.disabled).toBe(true);

    // and unmounting never invoked a cancellation of its own
    expect(fake.callsFor("agent_update_cancel")).toHaveLength(1);
    expect(fake.callsFor("agent_updates_cancel_all")).toHaveLength(1);
  });

  it("a live cancellation event disables the row on a surface that never clicked anything", async () => {
    unlisteners.push(...(await (async () => {
      fake.resolve("get_agent_update_status", null);
      return wireAgentUpdateListeners();
    })()));
    fake.emitFromBackend("agent_updates_started", {
      nodes: [node("a", "A"), node("b", "B")],
    });
    fake.emitFromBackend("agent_update_command_started", node("a", "A"));
    expect(byTestId<HTMLButtonElement>("agent-update.node.a.cancel").disabled).toBe(false);

    fake.emitFromBackend("agent_update_cancellation_changed", {
      cancelRequested: [ref("a", "A")],
      cancelAllRequested: true,
    });
    expect(byTestId<HTMLButtonElement>("agent-update.node.a.cancel").disabled).toBe(true);
    expect(byTestId("agent-update.node.a.state").textContent).toBe("Cancelling...");
    expect(byTestId<HTMLButtonElement>("agent-update.cancel-all").disabled).toBe(true);

    // the terminal cancellation removes the control and prints the outcome
    fake.emitFromBackend("agent_update_command_finished", cancelled("a", "A"));
    expect(query("agent-update.node.a.cancel")).toBeNull();
    expect(byTestId("agent-update.node.a.detail").textContent).toBe("Cancelled");
    expect(toastStore.items).toHaveLength(0);
  });
});
