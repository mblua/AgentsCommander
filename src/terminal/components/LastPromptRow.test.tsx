// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { createSignal } from "solid-js";
import { FakeTransport } from "../../shared/testing/fake-transport";
import { renderWithFakeTransport, session, waitFor } from "../../shared/testing/ui-harness";
import { terminalStore } from "../stores/terminal";
import LastPromptRow from "./LastPromptRow";

vi.mock("../../shared/platform", () => ({ isTauri: true, isBrowser: false }));

const selector = '[data-ac-testid="sidebar.questionBoard"]';
const hint = "Enable the web server in Settings to open the question board.";

function mount() {
  const fake = new FakeTransport();
  fake.resolve("list_sessions", [
    session({ id: "active", lastPrompt: "active prompt" }),
    session({ id: "locked", lastPrompt: "locked prompt" }),
  ]);
  fake.resolve("question_board_status", { openCount: 0, rooms: [] });
  const [id, setId] = createSignal<string>();
  const view = renderWithFakeTransport(() => <LastPromptRow sessionId={id()} />, fake);
  return { ...view, setId, button: view.root.querySelector<HTMLButtonElement>(selector)! };
}

afterEach(() => {
  terminalStore.resetForTests();
  vi.useRealTimers();
});

describe("LastPromptRow", () => {
  it("keeps one sibling button while the active or locked prompt changes", async () => {
    const { root, fake, setId, button, cleanup } = mount();
    try {
      const panel = root.querySelector(".last-prompt-row > .last-prompt-panel")!;
      const prompt = () => panel.querySelector(".last-prompt-text")?.textContent;
      expect(panel.nextElementSibling?.matches(".question-board-slot")).toBe(true);
      expect(button.parentElement).toBe(panel.nextElementSibling);
      expect(button.classList.contains("toolbar-gear-btn")).toBe(false);
      expect(prompt()).toBe("...");

      terminalStore.setActiveSessionForTests("active");
      await waitFor(() => expect(prompt()).toBe("active prompt"));
      setId("locked");
      expect(prompt()).toBe("locked prompt");
      fake.emitFromBackend("last_prompt", { sessionId: "active", text: "updated" });
      expect(prompt()).toBe("locked prompt");
      fake.emitFromBackend("last_prompt", { sessionId: "locked", text: "" });
      expect(prompt()).toBe("...");
      fake.emitFromBackend("last_prompt", { sessionId: "locked", text: "new" });
      expect(prompt()).toBe("new");
      setId(undefined);
      expect(prompt()).toBe("updated");
      expect(root.querySelectorAll(selector)).toHaveLength(1);
      expect(root.querySelector(selector)).toBe(button);
    } finally {
      cleanup();
    }
  });

  it("restarts one settings alert on each failure and cancels it on exit", async () => {
    vi.useFakeTimers();
    const { root, fake, button, cleanup } = mount();
    fake.reject("question_board_open", "raw backend failure");
    const alert = () => root.querySelector('.toast-error[role="alert"]');
    try {
      button.click();
      await vi.advanceTimersByTimeAsync(0);
      expect(fake.callsFor("question_board_open")).toHaveLength(1);
      const first = alert();
      expect(first?.textContent).toBe(hint);
      expect(root.innerHTML).not.toContain("raw backend failure");

      await vi.advanceTimersByTimeAsync(2000);
      button.click();
      await vi.advanceTimersByTimeAsync(0);
      expect(fake.callsFor("question_board_open")).toHaveLength(2);
      expect(alert()).not.toBe(first);
      expect(root.querySelectorAll(".toast-error")).toHaveLength(1);
      await vi.advanceTimersByTimeAsync(2999);
      expect(alert()?.textContent).toBe(hint);
      await vi.advanceTimersByTimeAsync(1);
      expect(alert()).toBeNull();

      button.click();
      await vi.advanceTimersByTimeAsync(0);
      expect(alert()?.textContent).toBe(hint);
      expect(vi.getTimerCount()).toBe(1);
    } finally {
      cleanup();
    }
    expect(vi.getTimerCount()).toBe(0);
  });
});
