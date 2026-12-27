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
  boardButton: null,
};
const FRONT: Partial<UpdateText> = { front: true };
const OPEN_BOARD: Partial<UpdateText> = {
  boardButton: { text: "Open QB Focused", showing: false },
};
const SHOWN_BOARD: Partial<UpdateText> = {
  boardButton: { text: "Showing QB Focused", showing: true },
};

let cleanup: (() => void) | undefined;
afterEach(() => cleanup?.());

function mount(
  text: Partial<UpdateText> = {},
  {
    opened = false, dismissed = false, projectName = "Foo", color = null as string | null,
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
      {...pressed}
    />
  ));
  cleanup = rendered.cleanup;
  const get = (selector: string) => rendered.root.querySelector<HTMLElement>(selector)!;
  const button = (label: string) =>
    [...rendered.root.querySelectorAll("button")].find((b) => b.textContent === label)!;
  /** How many times each callback was called, without the ones that were not. */
  const calls = () => Object.fromEntries(Object.entries(pressed)
    .map(([name, callback]) => [name, callback.mock.calls.length] as const)
    .filter(([, count]) => count > 0));
  const labels = () =>
    [...rendered.root.querySelectorAll("button:not(.update-entry-main)")]
      .map((b) => b.textContent);
  return { pressed, calls, labels, get, button, root: rendered.root };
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
    const dismissed = mount({ dismissButton: "Restore" }, { opened: true, dismissed: true });
    expect(dismissed.get(".update-entry").classList).not.toContain("dimmed");
    expect(dismissed.get(".update-opened-mark").textContent).toBe("✓ Opened");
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

  it.each([
    ["in the list", "Dismiss", {}, {}],
    ["while in front", "Dismiss", FRONT, {}],
    ["among the dismissed", "Restore", { dismissButton: "Restore" }, { dismissed: true }],
  ] as const)("has only its own buttons, %s", (_where, dismiss, text, flags) => {
    expect(mount(text, flags).labels()).toEqual([dismiss]);
    cleanup?.();
    const { labels, root } = mount({ ...text, ...OPEN_BOARD }, flags);
    expect(labels()).toEqual([dismiss, "Open QB Focused"]);
    expect(root.querySelectorAll(".update-entry-main")).toHaveLength(1);
  });

  it("reaches every button with the keyboard", () => {
    const { root, get } = mount(OPEN_BOARD);
    const buttons = [...root.querySelectorAll("button")];
    expect(buttons.map((b) => b.tabIndex)).toEqual([0, 0, 0]);
    expect(buttons.some((b) => b.disabled)).toBe(false);
    // The browser turns Enter and Space on a button into a click; jsdom does not.
    expect(get(".update-entry-main").tagName).toBe("BUTTON");
  });

  it.each([".update-entry-main", ".update-entry-title", ".update-entry-actions", ".update-entry"])(
    "reports one press or one menu on %s", (place) => {
      const { get, calls, pressed } = mount(OPEN_BOARD);
      click(get(place));
      expect(calls()).toEqual({ onPress: 1 });
      contextMenu(get(place));
      expect(calls()).toEqual({ onPress: 1, onMenu: 1 });
      expect(pressed.onMenu.mock.calls[0][0]).toBeInstanceOf(MouseEvent);
    },
  );

  it.each([
    ["Dismiss", {}, { onDismissOrRestore: 1 }],
    ["Restore", { dismissButton: "Restore" }, { onDismissOrRestore: 1 }],
    ["Open QB Focused", OPEN_BOARD, { onOpenBoard: 1 }],
    ["Showing QB Focused", SHOWN_BOARD, {}],
  ] as const)("does only what %s says, and opens no menu on it", (label, text, expected) => {
    const { button, calls } = mount(text);
    contextMenu(button(label));
    expect(calls()).toEqual({});
    click(button(label));
    expect(calls()).toEqual(expected);
  });

  it("says that the question board is already showing the room", () => {
    const shown = mount(SHOWN_BOARD).button("Showing QB Focused");
    expect(shown.getAttribute("aria-disabled")).toBe("true");
    expect(shown.classList).toContain("showing");
    expect(shown.title).toBe("The question board is showing this room");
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
