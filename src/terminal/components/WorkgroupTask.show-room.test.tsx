// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { onShowRoomRequested } from "../../shared/show-room";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  click, renderWithFakeTransport, resetUiStoresForTests, session,
} from "../../shared/testing/ui-harness";
import { declValue, scanRules } from "../../sidebar/styles/css-test-helpers";
import { terminalStore } from "../stores/terminal";
import WorkgroupTask from "./WorkgroupTask";

const moduleUrl = import.meta.url;
const CWD = "C:/Project/.ac/room-1/__agent_dev";
let fake: FakeTransport;
let cleanup = () => {};

function mount(detached?: boolean) {
  const view = renderWithFakeTransport(() => <WorkgroupTask detached={detached} />, fake);
  cleanup = view.cleanup;
  return {
    root: view.root,
    button: view.root.querySelector<HTMLButtonElement>(".show-room-button")!,
  };
}

beforeEach(() => {
  resetUiStoresForTests();
  vi.spyOn(console, "error").mockImplementation(() => {});
  fake = new FakeTransport();
  terminalStore.bindLockedSession(session({ id: "one", workingDirectory: CWD }), 0);
});
afterEach(() => {
  cleanup();
  resetUiStoresForTests();
  vi.restoreAllMocks();
});

describe("Show Room button", () => {
  it("has its own section at the right of the panel, and leaves pencil and broom there", () => {
    const { root, button } = mount();
    const panel = root.querySelector(".workgroup-task-row > .workgroup-task-panel")!;
    expect(panel.nextElementSibling?.className).toBe("show-room-slot");
    expect(button.parentElement).toBe(panel.nextElementSibling);
    expect([button.title, button.getAttribute("aria-label")]).toEqual(["Show Room", "Show Room"]);
    expect(panel.querySelectorAll(".workgroup-task-header .workgroup-task-action")).toHaveLength(2);
  });

  it("shares size, alignment and divider with the question board section", () => {
    const css = readFileSync(new URL("../styles/terminal.css", moduleUrl), "utf8");
    const rules = scanRules(css.replace(/\/\*[\s\S]*?\*\//g, ""));
    const bodies = (selector: string) => rules
      .filter((rule) => rule.selectors.includes(selector)).map(({ body }) => body);
    for (const [ours, theirs] of [
      [".show-room-slot", ".question-board-slot"],
      [".browser-terminal .show-room-slot", ".browser-terminal .question-board-slot"],
      ["html.light-theme .show-room-slot", "html.light-theme .question-board-slot"],
      [".show-room-button", ".question-board-button"],
      [".show-room-button:hover:not(:disabled)", ".question-board-button:hover"],
      [".show-room-button:focus-visible", ".question-board-button:focus-visible"],
    ]) {
      expect(bodies(ours), ours).toHaveLength(1);
      expect(bodies(ours), ours).toEqual(bodies(theirs));
    }
    expect(declValue(bodies(".show-room-button")[0], "width")).toBe("48px");
    // The section stays at the right of the panel, and the panel takes the rest of the row.
    expect(declValue(bodies(".workgroup-task-row").join(";"), "display")).toBe("flex");
    expect(declValue(bodies(".workgroup-task-panel").join(";"), "flex")).toBe("1");
  });

  it("asks the sidebar of its window for the folder of its session", async () => {
    const { button } = mount();
    const show = vi.fn();
    const stop = onShowRoomRequested(show);
    click(button);
    stop();
    expect(show.mock.calls).toEqual([[CWD]]);
    expect(fake.calls).toEqual([]);
  });

  it("asks the main window from a detached one, and shows a failure in the panel", async () => {
    const { root, button } = mount(true);
    const error = () => root.querySelector('[data-ac-testid="workgroupTask.mutationError"]');
    fake.reject("focus_main_window", "no window");
    click(button);
    await vi.waitFor(() => expect(error()?.textContent).toBe(
      "The room could not be shown. Try again.",
    ));
    fake.resolve("focus_main_window", null);
    click(button);
    expect(error()).toBeNull();
    await vi.waitFor(() => expect(fake.lastCall("broadcast_event")?.args).toEqual({
      event: "show_room_requested", payload: { workingDirectory: CWD },
    }));
  });

  it("is disabled without a session", () => {
    terminalStore.clearLockedSession();
    expect(mount().button.disabled).toBe(true);
  });
});
