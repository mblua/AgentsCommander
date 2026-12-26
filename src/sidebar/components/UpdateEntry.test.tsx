// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { projectColorStyle } from "../../shared/project-color";
import { click, contextMenu, renderWithFakeTransport } from "../../shared/testing/ui-harness";
import type { UpdateText } from "../update-entry";
import UpdateEntry from "./UpdateEntry";

const STOPPED: UpdateText = {
  title: "Ship the release",
  state: "stopped",
  label: null,
  time: "Stopped 3m ago",
  summary: "Build ready",
  dismissButton: "Dismiss",
  front: false,
  orchestratorFront: false,
  boardButton: null,
};
const FRONT: Partial<UpdateText> = { front: true };

let cleanup: (() => void) | undefined;
afterEach(() => cleanup?.());

function mount(
  text: Partial<UpdateText> = {},
  {
    opened = false, dismissed = false, blocked = false, projectName = "Foo",
    color = null as string | null,
  } = {},
) {
  const pressed = {
    onPress: vi.fn(), onMenu: vi.fn(), onDismissOrRestore: vi.fn(), onOpenBoard: vi.fn(),
  };
  const rendered = renderWithFakeTransport(() => (
    <UpdateEntry
      text={{ ...STOPPED, ...text }}
      entry={{ stoppedAt: 0, opened, dismissed, closedWhileWorking: false }}
      projectName={projectName}
      projectStyle={projectColorStyle(color)}
      roomName="room-1-x"
      blocked={blocked}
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
    for (const label of ["Restore", "Open QB Focused"]) {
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
    expect(buttons.map((b) => b.tabIndex)).toEqual([0, 0, 0]);
    expect(buttons.slice(1).map((b) => b.textContent)).toEqual(["Dismiss", "Open QB Focused"]);
    expect(buttons.some((b) => b.disabled)).toBe(false);
    const reports = [pressed.onPress, pressed.onDismissOrRestore, pressed.onOpenBoard];
    buttons.forEach((b, index) => {
      click(b);
      expect(reports.map((report) => report.mock.calls.length))
        .toEqual(reports.map((_, other) => (other <= index ? 1 : 0)));
    });
  });

  it("ignores the button of a question board that is already showing", () => {
    const board = { text: "Showing QB Focused", showing: true };
    const { pressed, button } = mount({ boardButton: board });
    const showing = button("Showing QB Focused");
    expect(showing.getAttribute("aria-disabled")).toBe("true");
    expect(showing.classList).toContain("showing");
    expect(showing.title).toBe("The question board is showing this room");
    click(showing);
    expect(pressed.onOpenBoard).not.toHaveBeenCalled();
  });

  it("ignores a click while it is blocked", () => {
    const { pressed, get } = mount({}, { blocked: true });
    expect(get(".update-entry-main").getAttribute("aria-disabled")).toBe("true");
    click(get(".update-entry-main"));
    expect(pressed.onPress).not.toHaveBeenCalled();
  });

  it("asks for the menu on the entry, and not on its buttons", () => {
    const showing = { text: "Showing QB Focused", showing: true };
    const { pressed, get, button } = mount({ boardButton: showing });
    for (const label of ["Dismiss", "Showing QB Focused"]) contextMenu(button(label));
    expect(pressed.onMenu).not.toHaveBeenCalled();
    for (const place of [".update-entry-title", ".update-entry-main", ".update-entry-actions"]) {
      contextMenu(get(place));
    }
    expect(pressed.onMenu).toHaveBeenCalledTimes(3);
    expect(pressed.onPress).not.toHaveBeenCalled();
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
