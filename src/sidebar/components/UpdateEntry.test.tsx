// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { projectColorStyle } from "../../shared/project-color";
import { click, renderWithFakeTransport } from "../../shared/testing/ui-harness";
import type { UpdateText } from "../update-entry";
import UpdateEntry from "./UpdateEntry";

const STOPPED: UpdateText = {
  title: "Ship the release",
  state: "stopped",
  label: null,
  time: "Stopped 3m ago",
  summary: "Build ready",
  dismissButton: "Dismiss",
  terminalButton: { text: "Open Orchestrator", showing: false },
  boardButton: null,
};
const FRONT: Partial<UpdateText> = { terminalButton: { text: "Showing Terminal", showing: true } };

let cleanup: (() => void) | undefined;
afterEach(() => cleanup?.());

function mount(
  text: Partial<UpdateText> = {},
  {
    opened = false, dismissed = false, terminalBlocked = false, projectName = "Foo",
    color = null as string | null,
  } = {},
) {
  const pressed = {
    onPress: vi.fn(), onDismissOrRestore: vi.fn(), onOpenTerminal: vi.fn(), onOpenBoard: vi.fn(),
  };
  const rendered = renderWithFakeTransport(() => (
    <UpdateEntry
      text={{ ...STOPPED, ...text }}
      entry={{ stoppedAt: 0, opened, dismissed, closedWhileWorking: false }}
      projectName={projectName}
      projectStyle={projectColorStyle(color)}
      roomName="room-1-x"
      terminalBlocked={terminalBlocked}
      {...pressed}
    />
  ));
  cleanup = rendered.cleanup;
  const get = (selector: string) => rendered.root.querySelector<HTMLElement>(selector)!;
  const button = (label: string) =>
    [...rendered.root.querySelectorAll("button")].find((b) => b.textContent === label)!;
  return { pressed, get, button, root: rendered.root };
}

describe("UpdateEntry", () => {
  it("shows the time as the state, or a label next to it", () => {
    const plain = mount();
    expect(plain.get(".update-state.stopped").textContent).toBe("Stopped 3m ago");
    expect(plain.root.querySelector(".update-time")).toBeNull();
    cleanup?.();
    const labelled = mount({ state: "question", label: "Needs your answer" });
    expect(labelled.get(".update-state.question").textContent).toBe("Needs your answer");
    expect(labelled.get(".update-time").textContent).toBe("Stopped 3m ago");
  });

  it("shows title, summary, project and room, and no repository", () => {
    const { get, root } = mount();
    expect(get(".update-entry-title").textContent).toBe("Ship the release");
    expect(get(".update-entry-summary").textContent).toBe("Build ready");
    const badges = [...root.querySelectorAll(".ac-discovery-badge")];
    expect(badges.map((badge) => badge.textContent)).toEqual(["Foo", "room-1-x"]);
  });

  it.each([
    ["pending", {}, {}],
    ["waiting", {}, { opened: true }],
    ["waiting", FRONT, {}],
    ["offline", { state: "closed" }, { opened: true }],
    ["offline", { state: "closed-working" }, {}],
  ] as const)("draws the %s dot for %j %j", (dot, text, flags) => {
    expect(mount(text, flags).get(".session-item-status").className)
      .toBe(`session-item-status ${dot}`);
  });

  it("dims an opened entry, but not among the dismissed ones", () => {
    const opened = mount({}, { opened: true });
    expect(opened.get(".update-entry").classList).toContain("dimmed");
    expect(opened.get(".update-opened-mark").textContent).toBe("✓ Opened");
    cleanup?.();
    const board = { text: "Open QB Focused", showing: false };
    const dismissed = mount(
      { dismissButton: "Restore", boardButton: board }, { opened: true, dismissed: true },
    );
    expect(dismissed.get(".update-entry").classList).not.toContain("dimmed");
    expect(dismissed.get(".update-opened-mark").textContent).toBe("✓ Opened");
    for (const label of ["Restore", "Open Orchestrator", "Open QB Focused"]) {
      expect(dismissed.button(label)).toBeDefined();
    }
  });

  it("marks the entry whose terminal is in front", () => {
    expect(mount(FRONT).get(".update-entry").classList).toContain("front");
    cleanup?.();
    expect(mount().get(".update-entry").classList).not.toContain("front");
  });

  it("colors the project chip, and leaves it plain without a color", () => {
    const colored = mount({}, { color: "#eee123" }).get(".ac-discovery-badge");
    expect(colored.style.background).toBe("rgb(238, 225, 35)");
    cleanup?.();
    expect(mount().get(".ac-discovery-badge").getAttribute("style")).toBeNull();
  });

  it("reaches every button with the keyboard and reports each press", () => {
    const { pressed, root } = mount({ boardButton: { text: "Open QB Focused", showing: false } });
    const buttons = [...root.querySelectorAll("button")];
    expect(buttons.map((b) => b.tabIndex)).toEqual([0, 0, 0, 0]);
    expect(buttons.some((b) => b.disabled)).toBe(false);
    const reports = [
      pressed.onPress, pressed.onDismissOrRestore, pressed.onOpenTerminal, pressed.onOpenBoard,
    ];
    buttons.forEach((b, index) => {
      click(b);
      expect(reports.map((report) => report.mock.calls.length))
        .toEqual(reports.map((_, other) => (other <= index ? 1 : 0)));
    });
  });

  it("ignores the buttons of what is already showing", () => {
    const board = { text: "Showing QB Focused", showing: true };
    const { pressed, button } = mount({ ...FRONT, boardButton: board });
    for (const label of ["Showing Terminal", "Showing QB Focused"]) {
      expect(button(label).getAttribute("aria-disabled")).toBe("true");
      expect(button(label).classList).toContain("showing");
      click(button(label));
    }
    expect(button("Showing QB Focused").title).toBe("The question board is showing this room");
    expect(pressed.onOpenTerminal).not.toHaveBeenCalled();
    expect(pressed.onOpenBoard).not.toHaveBeenCalled();
  });

  it("ignores the terminal button while the room opens", () => {
    const reopen = { terminalButton: { text: "Reopen room", showing: false } };
    const { pressed, button } = mount(reopen, { terminalBlocked: true });
    expect(button("Reopen room").getAttribute("aria-disabled")).toBe("true");
    expect(button("Reopen room").classList).not.toContain("showing");
    click(button("Reopen room"));
    expect(pressed.onOpenTerminal).not.toHaveBeenCalled();
  });

  it("writes names and texts with HTML as plain text", () => {
    const html = '<img src="x" onerror="alert(1)">';
    const { get, root } = mount({ title: html, summary: html }, { projectName: html });
    expect(root.querySelector("img")).toBeNull();
    for (const place of ["title", "summary"]) {
      expect(get(`.update-entry-${place}`).textContent).toBe(html);
    }
    expect(get(".ac-discovery-badge").textContent).toBe(html);
  });
});
