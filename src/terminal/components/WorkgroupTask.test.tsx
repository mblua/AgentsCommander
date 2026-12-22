// @vitest-environment jsdom
//
// Section 9.1 frontend tests / section 15.4. F6
// (`WorkgroupTask.tsx:74`, `hasWorkgroupContext`) gates the TASK.md Edit and
// Clean buttons. Left unrewired it leaves both buttons permanently disabled in
// every Room, and it fails silently: nothing errors, the buttons are simply
// never clickable.
//
// The gate's case sensitivity is load-bearing and the component says so at
// :72-73: the backend is byte-exact (`session/session.rs:249` now calls
// `has_entity_prefix`), so a case-insensitive UX gate would enable buttons
// whose every click fails. Section 5.4 preserves each call site's exact case
// sensitivity, which is why F6 is a different helper from the rail's F4/F5.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import WorkgroupTask from "./WorkgroupTask";
import { terminalStore } from "../stores/terminal";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  renderWithFakeTransport,
  resetUiStoresForTests,
  session,
  waitFor,
} from "../../shared/testing/ui-harness";

/** The two buttons F6 gates, in render order: Edit then Clean. */
function actionButtons(): HTMLButtonElement[] {
  return ["edit", "clean"].flatMap(id => Array.from(
    document.querySelectorAll<HTMLButtonElement>(`[data-ac-testid="workgroupTask.${id}"]`)
  ));
}

/** Bind a live session whose cwd is `cwd`, then render the component. */
async function renderWithCwd(
  cwd: string, fake = new FakeTransport()
): Promise<{ cleanup: () => void }> {
  terminalStore.bindLockedSession(
    session({
      id: "session-1614",
      name: "agent",
      workingDirectory: cwd,
      status: "running",
    }),
    0
  );
  fake.resolve("task_get_title", null);
  const rendered = renderWithFakeTransport(() => <WorkgroupTask />, fake);
  await waitFor(() => expect(actionButtons()).toHaveLength(2));
  return rendered;
}

describe("WorkgroupTask, F6 dual-prefix gate", () => {
  beforeEach(() => {
    resetUiStoresForTests();
    terminalStore.resetForTests();
  });

  afterEach(() => {
    resetUiStoresForTests();
    terminalStore.resetForTests();
    document.body.replaceChildren();
  });

  it("enables the Task buttons in a Room cwd", async () => {
    const rendered = await renderWithCwd("C:\\P\\.ac\\room-1-t\\__agent_x");
    try {
      for (const button of actionButtons()) {
        expect(button.disabled).toBe(false);
      }
    } finally {
      rendered.cleanup();
    }
  });

  it("still enables the Task buttons in a legacy Workgroup cwd", async () => {
    // Rule P2: the legacy case is kept, not converted. Dual-prefix acceptance
    // is only testable while a wg-* case still exists.
    const rendered = await renderWithCwd("C:\\P\\.ac\\wg-1-t\\__agent_x");
    try {
      for (const button of actionButtons()) {
        expect(button.disabled).toBe(false);
      }
    } finally {
      rendered.cleanup();
    }
  });

  it.each([
    [
      "stays disabled for an uppercase ROOM- directory, matching the byte-exact backend",
      "C:\\P\\.ac\\ROOM-1-t\\__agent_x",
    ],
    [
      "stays disabled for an uppercase WG- directory, exactly as it does today",
      "C:\\P\\.ac\\WG-1-t\\__agent_x",
    ],
    ["stays disabled outside any entity directory", "C:\\P\\some\\other\\place"],
    [
      "is not fooled by a directory that merely starts with the prefix letters",
      "C:\\P\\.ac\\roomy-1-t\\__agent_x",
    ],
  ])("%s", async (_name, cwd) => {
    const rendered = await renderWithCwd(cwd);
    try {
      for (const button of actionButtons()) {
        expect(button.disabled).toBe(true);
      }
    } finally {
      rendered.cleanup();
    }
  });
});

describe("WorkgroupTask, frontmatter title parsing", () => {
  beforeEach(() => {
    resetUiStoresForTests();
    terminalStore.resetForTests();
  });

  afterEach(() => {
    resetUiStoresForTests();
    terminalStore.resetForTests();
    document.body.replaceChildren();
  });

  async function shownTitle(task: string): Promise<string | null> {
    const rendered = await renderWithCwd("C:\\P\\.ac\\room-1-t\\__agent_x");
    try {
      terminalStore.setActiveWorkgroupTask(task);
      actionButtons()[0].click();
      await waitFor(() => expect(
        document.querySelector('[data-ac-testid="workgroupTask.titleInput"]')
      ).toBeTruthy());
      return document
        .querySelector<HTMLInputElement>('[data-ac-testid="workgroupTask.titleInput"]')
        ?.value || null;
    } finally {
      rendered.cleanup();
    }
  }

  it("unescapes doubled quotes inside a single-quoted title", async () => {
    expect(await shownTitle("---\ntitle: 'it''s'\n---\nbody")).toBe("it's");
  });

  it("keeps the first title line, matched case-insensitively", async () => {
    expect(await shownTitle('---\nfoo: 1\nTITLE: "x"\ntitle: y\n---\n')).toBe("x");
  });

  it("shows no title when the frontmatter has no closer", async () => {
    expect(await shownTitle("---\ntitle: a\n")).toBeNull();
  });

  it.each([
    { task: '\uFEFF---\t\r\nTITLE: "CRLF"\r\n---\u00a0\r\n body\r\n', title: "CRLF" },
    { task: "--- \t\ntitle: eof\n---\u2028", title: "eof" },
    { task: " ---\ntitle: leading space\n---\n", title: null },
    { task: "---\ntitle: bad closer\n----\nraw\n", title: null },
    { task: "---\u200B\ntitle: lookalike\n---\n", title: null },
  ])("shows $title for frontmatter with exact delimiters", async ({ task, title }) => {
    expect(await shownTitle(task)).toBe(title);
  });
});

describe("P4 authoritative description and accessible status", () => {
  const root = "C:/P/.ac/room-1-t";
  const snapshot = (overrides = {}) => ({
    workgroupRoot: root, task: "raw machine content", taskTitle: "Human title",
    description: "<b>Human description</b>\nSecond line", status: "Issue 2842\nIn progress",
    revision: "topic:4", statusRecord: null, tailIncomplete: false, ...overrides,
  });
  function publish(overrides = {}) {
    terminalStore.acceptTaskSnapshot(
      snapshot(overrides), terminalStore.beginTaskRead(), terminalStore.taskWriteSeq
    );
  }
  beforeEach(() => { terminalStore.resetForTests(); resetUiStoresForTests(); });
  afterEach(() => {
    vi.useRealTimers();
    terminalStore.resetForTests();
    resetUiStoresForTests();
    document.body.replaceChildren();
  });


  it("exposes unique semantic targets through editor, mutation and disposal", async () => {
    const fake = new FakeTransport();
    let settle: (value: unknown) => void = () => {};
    fake.onInvoke("task_set_title", () => new Promise(resolve => { settle = resolve; }));
    const view = await renderWithCwd(root + "/__agent_x", fake);
    const target = <T extends HTMLElement>(id: string, role: string): T => {
      const nodes = document.querySelectorAll<T>(`[data-ac-testid="workgroupTask.${id}"]`);
      expect(nodes).toHaveLength(1); expect(nodes[0].getAttribute("data-ac-role")).toBe(role);
      return nodes[0];
    };
    try {
      target("root", "surface");
      expect(target("readMessage", "status").textContent).toBe("Loading task…");
      publish({ tailIncomplete: true });
      target("title", "surface"); target("description", "surface");
      expect(target("tooltip", "overlay").style.display).toBe("none");
      target("historyIncomplete", "status");
      target<HTMLButtonElement>("edit", "button").click();
      await waitFor(() => expect(
        document.querySelector('[data-ac-testid="workgroupTask.titleInput"]')
      ).toBeTruthy());
      const input = target<HTMLInputElement>("titleInput", "textbox");
      input.value = ""; input.dispatchEvent(new Event("input", { bubbles: true }));
      expect(target<HTMLButtonElement>("save", "button").disabled).toBe(true);
      target<HTMLButtonElement>("cancel", "button").click();
      expect(fake.callsFor("task_set_title")).toHaveLength(0);
      target<HTMLButtonElement>("edit", "button").click();
      await waitFor(() => expect(
        document.querySelector('[data-ac-testid="workgroupTask.titleInput"]')
      ).toBeTruthy());
      const draft = target<HTMLInputElement>("titleInput", "textbox");
      draft.value = "New title"; draft.dispatchEvent(new Event("input", { bubbles: true }));
      target<HTMLButtonElement>("save", "button").click();
      await waitFor(() => expect(fake.callsFor("task_set_title")).toHaveLength(1));
      expect(fake.callsFor("task_set_title")[0].args).toEqual({
        sessionId: "session-1614", title: "New title"
      });
      expect(target<HTMLButtonElement>("edit", "button").disabled).toBe(true);
      expect(target<HTMLButtonElement>("clean", "button").disabled).toBe(true);
      expect(target<HTMLButtonElement>("save", "button").disabled).toBe(true);
      settle({ workgroupRoot: root, task: "New title" });
      await waitFor(() => expect(
        document.querySelector('[data-ac-testid="workgroupTask.titleInput"]')
      ).toBeNull());
      expect(fake.callsFor("task_clean")).toHaveLength(0);
      expect(fake.callsFor("task_clean_at")).toHaveLength(0);
      publish();
      fake.reject("task_set_title", "Title failed");
      target<HTMLButtonElement>("edit", "button").click();
      await waitFor(() => expect(
        document.querySelector('[data-ac-testid="workgroupTask.titleInput"]')
      ).toBeTruthy());
      target<HTMLButtonElement>("save", "button").click();
      await waitFor(() => expect(
        target("mutationError", "status").textContent
      ).toContain("Title failed"));
    } finally { view.cleanup(); }
    expect(document.querySelectorAll('[data-ac-testid^="workgroupTask."]')).toHaveLength(0);
  });

  it("renders escaped human description and full status only in the Portal tooltip", async () => {
    const view = await renderWithCwd(root + "/__agent_x");
    try {
      expect(document.body.textContent).toContain("Loading task…");
      expect(document.querySelector('[data-ac-testid="workgroupTask.title"]')).toBeNull();
      publish();
      const title = document.querySelector<HTMLElement>('[data-ac-testid="workgroupTask.title"]')!;
      expect(title.textContent).toBe("Human title");
      expect(title.tabIndex).toBe(0);
      expect(
        document.querySelector('[data-ac-testid="workgroupTask.description"]')?.textContent
      ).toBe(snapshot().description);
      expect(document.querySelector(".workgroup-task-text b")).toBeNull();
      const tooltip =
        document.querySelector<HTMLElement>('[data-ac-testid="workgroupTask.tooltip"]')!;
      expect(tooltip.textContent).toBe(snapshot().status);
      expect(title.getAttribute("aria-describedby")).toBe(tooltip.id);
      expect(
        document.querySelector('[data-ac-testid="workgroupTask.root"]')?.contains(tooltip)
      ).toBe(false);
      title.getBoundingClientRect = () => ({
        left: 20, right: 120, top: 20, bottom: 40,
        width: 100, height: 20, x: 20, y: 20, toJSON: () => ({})
      });
      title.focus();
      await waitFor(() => expect(tooltip.style.display).toBe("block"));
      expect(tooltip.style.display).toBe("block");
      title.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      expect(tooltip.style.display).toBe("none");
      window.dispatchEvent(new Event("resize"));
      publish({ status: "Refreshed status" });
      expect(
        document.querySelector<HTMLElement>('[data-ac-testid="workgroupTask.tooltip"]')!
          .style.display
      ).toBe("none");
      title.blur(); title.focus();
      await waitFor(() => expect(
        document.querySelector<HTMLElement>('[data-ac-testid="workgroupTask.tooltip"]')!
          .style.display
      ).toBe("block"));
      expect(
        document.querySelector<HTMLElement>('[data-ac-testid="workgroupTask.tooltip"]')!
          .style.display
      ).toBe("block");
    } finally { view.cleanup(); }
  });

  it("retains human text on refresh/error while withholding stale tooltip", async () => {
    const view = await renderWithCwd(root + "/__agent_x");
    try {
      publish();
      terminalStore.invalidateTask(root);
      expect(document.body.textContent).toContain("Refreshing task…");
      expect(document.querySelector('[data-ac-testid="workgroupTask.tooltip"]')).toBeNull();
      expect(
        document.querySelector('[data-ac-testid="workgroupTask.description"]')?.textContent
      ).toBe(snapshot().description);
      terminalStore.failTaskRead(terminalStore.beginTaskRead());
      expect(document.body.textContent).toContain("Could not refresh the task.");
      expect(document.querySelector('[data-ac-testid="workgroupTask.tooltip"]')).toBeNull();
      publish({ taskTitle: null, status: null, revision: "legacy:0", tailIncomplete: true });
      expect(
        document.querySelector('[data-ac-testid="workgroupTask.title"]')?.textContent
      ).toBe("--No title specified--");
      expect(
        document.querySelector('[data-ac-testid="workgroupTask.title"]')
          ?.hasAttribute("aria-describedby")
      ).toBe(false);
      expect(document.body.textContent).toContain("Task history is incomplete.");
    } finally { view.cleanup(); }
  });

  it("shows initial read error separately from a legacy null success", async () => {
    const view = await renderWithCwd(root + "/__agent_x");
    try {
      terminalStore.failTaskRead(terminalStore.beginTaskRead());
      expect(document.body.textContent).toContain("Could not read the task.");
      publish({ task: null, taskTitle: null, description: "", status: null });
      expect(
        document.querySelector('[data-ac-testid="workgroupTask.title"]')?.textContent
      ).toBe("--No title specified--");
      expect(document.body.textContent).not.toContain("Could not read");
    } finally { view.cleanup(); }
  });

  it("honors 150 ms pointer gap, tooltip entry, scroll keys and teardown", async () => {
    const view = await renderWithCwd(root + "/__agent_x");
    try {
      publish(); vi.useFakeTimers();
      const title = document.querySelector<HTMLElement>('[data-ac-testid="workgroupTask.title"]')!;
      const tooltip =
        document.querySelector<HTMLElement>('[data-ac-testid="workgroupTask.tooltip"]')!;
      title.getBoundingClientRect = () => ({
        left: 20, right: 120, top: 20, bottom: 40,
        width: 100, height: 20, x: 20, y: 20, toJSON: () => ({})
      });
      title.dispatchEvent(new Event("pointerenter"));
      title.dispatchEvent(new Event("pointerleave"));
      vi.advanceTimersByTime(149);
      expect(tooltip.style.display).toBe("block");
      tooltip.dispatchEvent(new Event("pointerenter"));
      vi.advanceTimersByTime(200);
      expect(tooltip.style.display).toBe("block");
      Object.defineProperties(tooltip, {
        scrollHeight: { value: 500 }, clientHeight: { value: 100 }
      });
      for (
        const [key, expected] of
        [["ArrowDown", 32], ["PageDown", 132], ["Home", 0], ["End", 500]] as const
      ) {
        const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
        title.dispatchEvent(event);
        expect(event.defaultPrevented).toBe(true);
        expect(tooltip.scrollTop).toBe(expected);
      }
      const tab = new KeyboardEvent("keydown", { key: "Tab", cancelable: true });
      title.dispatchEvent(tab); expect(tab.defaultPrevented).toBe(false);
      tooltip.dispatchEvent(new Event("pointerleave")); vi.advanceTimersByTime(150);
      expect(tooltip.style.display).toBe("none");
      view.cleanup();
      vi.runAllTimers();
      expect(document.querySelector('[data-ac-testid="workgroupTask.tooltip"]')).toBeNull();
    } finally { view.cleanup(); }
  });
  it("B3 hover Escape closes the tooltip while the focused terminal receives its key", async () => {
    const view = await renderWithCwd(root + "/__agent_x");
    try {
      publish();
      const title = document.querySelector<HTMLElement>('[data-ac-testid="workgroupTask.title"]')!;
      title.getBoundingClientRect = () => ({
        left: 20, right: 120, top: 20, bottom: 40,
        width: 100, height: 20, x: 20, y: 20, toJSON: () => ({})
      });
      const terminalInput = document.createElement("textarea");
      document.body.appendChild(terminalInput);
      terminalInput.focus();
      title.dispatchEvent(new Event("pointerenter"));
      await waitFor(() => expect(
        document.querySelector<HTMLElement>('[data-ac-testid="workgroupTask.tooltip"]')
          ?.style.display
      ).toBe("block"));
      const received = vi.fn(); terminalInput.addEventListener("keydown", received);
      const escape = new KeyboardEvent("keydown", {
        key: "Escape", bubbles: true, cancelable: true
      });
      terminalInput.dispatchEvent(escape);
      expect(received).toHaveBeenCalledOnce();
      expect(escape.defaultPrevented).toBe(false);
      expect(
        document.querySelector<HTMLElement>('[data-ac-testid="workgroupTask.tooltip"]')
          ?.style.display
      ).toBe("none");
      title.focus(); publish({ status: null });
      const noTooltipEscape = new KeyboardEvent("keydown", {
        key: "Escape", bubbles: true, cancelable: true
      });
      title.dispatchEvent(noTooltipEscape); expect(noTooltipEscape.defaultPrevented).toBe(false);
      terminalInput.remove();
    } finally { view.cleanup(); }
  });

  it(
    "preserves dismissal through confirmed null and closes without reopening after invalidation",
    async () => {
    const target = (id: string, role: string) => document.querySelector<HTMLElement>(
      '[data-ac-testid="workgroupTask.' + id + '"][data-ac-role="' + role + '"]'
    )!;
    const view = await renderWithCwd(root + "/__agent_x");
    try {
      publish();
      const title = target("title", "surface");
      title.getBoundingClientRect = () => ({
        left: 20, right: 120, top: 20, bottom: 40,
        width: 100, height: 20, x: 20, y: 20, toJSON: () => ({})
      });
      title.focus();
      await waitFor(() => expect(target("tooltip", "overlay").style.display).toBe("block"));
      title.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      publish({ status: null }); publish({ status: "returned" });
      expect(target("tooltip", "overlay").style.display).toBe("none");
      title.dispatchEvent(new FocusEvent("focus"));
      expect(target("tooltip", "overlay").style.display).toBe("none");
      title.blur(); title.focus();
      await waitFor(() => expect(target("tooltip", "overlay").style.display).toBe("block"));
      terminalStore.invalidateTask(root);
      terminalStore.failTaskRead(terminalStore.beginTaskRead());
      publish();
      expect(target("tooltip", "overlay").style.display).toBe("none");
      const escape = new KeyboardEvent("keydown", {
        key: "Escape", bubbles: true, cancelable: true
      });
      title.dispatchEvent(escape);
      expect(escape.defaultPrevented).toBe(false);
    } finally { view.cleanup(); }
  });

  it(
    "isolates repeated terminal owners and removes open-only listeners and pending work",
    async () => {
    const first = await renderWithCwd(root + "/__agent_x");
    const second = renderWithFakeTransport(() => <WorkgroupTask />, new FakeTransport());
    const add = vi.spyOn(document, "addEventListener");
    const remove = vi.spyOn(document, "removeEventListener");
    try {
      publish(); vi.useFakeTimers();
      const titles =
        [...document.querySelectorAll<HTMLElement>('[data-ac-testid="workgroupTask.title"]')];
      const overlays =
        [...document.querySelectorAll<HTMLElement>('[data-ac-testid="workgroupTask.tooltip"]')];
      expect(new Set(overlays.map(element => element.id)).size).toBe(2);
      for (const title of titles) {
        title.getBoundingClientRect = () => ({
          left: 20, right: 120, top: 20, bottom: 40,
          width: 100, height: 20, x: 20, y: 20, toJSON: () => ({})
        });
        title.dispatchEvent(new Event("pointerenter"));
      }
      vi.advanceTimersByTime(20);
      expect(overlays.every(element => element.style.display === "block")).toBe(true);
      titles[0].dispatchEvent(new Event("pointerleave"));
      vi.advanceTimersByTime(150);
      expect(overlays[0].style.display).toBe("none");
      expect(overlays[1].style.display).toBe("block");
      const added = add.mock.calls.filter(([event]) => event === "keydown");
      expect(added).toHaveLength(2);
      expect(remove.mock.calls.filter(([event]) => event === "keydown")).toHaveLength(1);
      window.dispatchEvent(new Event("resize"));
      titles[1].dispatchEvent(new Event("pointerleave"));
      second.cleanup(); first.cleanup();
      vi.runAllTimers();
      expect(remove.mock.calls.filter(([event]) => event === "keydown")).toHaveLength(2);
      expect(document.querySelector('[data-ac-testid="workgroupTask.tooltip"]')).toBeNull();
    } finally { first.cleanup(); second.cleanup(); add.mockRestore(); remove.mockRestore(); }
  });

  it(
    "N3 resolves the nearest room when no snapshot exists and uses the backend completion root",
    async () => {
    const nestedRoot = "C:/room-unrelated/project/.ac/room-2-real";
    const backendRoot = "C:/ROOM-unrelated/project/.ac/room-2-real";
    const fake = new FakeTransport();
    fake.resolve("task_clean", { workgroupRoot: backendRoot, task: null });
    const begin = vi.spyOn(terminalStore, "beginTaskMutation");
    const finish = vi.spyOn(terminalStore, "finishTaskMutation");
    const view = await renderWithCwd(nestedRoot + "/__agent_x", fake);
    try {
      actionButtons()[1].click();
      await waitFor(() => expect(document.querySelector(".quit-confirm-btn-quit")).toBeTruthy());
      document.querySelector<HTMLButtonElement>(".quit-confirm-btn-quit")!.click();
      await waitFor(() => expect(finish).toHaveBeenCalled());
      expect(begin).toHaveBeenCalledWith(nestedRoot);
      expect(finish).toHaveBeenCalledWith(backendRoot, true);
    } finally { begin.mockRestore(); finish.mockRestore(); view.cleanup(); }
  });

});
