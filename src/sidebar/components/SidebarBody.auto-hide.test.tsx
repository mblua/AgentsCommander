// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { createSignal } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setSidebarCompactMode } from "../../shared/sidebar-compact";
import {
  __disposeSettingsSubscriptionsForTests, settingsStore,
} from "../../shared/stores/settings";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  baseSettings, click, contextMenu, registerCompactHostForTests, renderWithFakeTransport,
  resetUiStoresForTests,
} from "../../shared/testing/ui-harness";
import type { MainSidebarSide } from "../../shared/types";
import { railHeldBy } from "../stores/rail-hold";
import { workgroupGroupsStore } from "../stores/workgroup-groups";
import { declProps, declValue, scanSheet, soleRuleBody } from "../styles/css-test-helpers";
import SidebarBody from "./SidebarBody";
import {
  createIndicatorGroupsConfig, createRailProject, createRailRoom, defaultIndicatorRooms,
  dispatchRailPointer, railButtonOf,
} from "./room-group-rail-fixtures";

// Under jsdom only a variable base keeps the file: URL that `readFileSync` accepts.
const moduleUrl = import.meta.url;
const PROJECT = createRailProject(defaultIndicatorRooms(createRailRoom));
const OTHER = { ...PROJECT, path: String.raw`C:\Other`, folderName: "Other" };
const byTestId = (id: string) => document.querySelector<HTMLElement>(`[data-ac-testid="${id}"]`);

let fake: FakeTransport;
let unmount = (): void => {};

beforeEach(() => {
  resetUiStoresForTests();
  vi.spyOn(console, "error").mockImplementation(() => {});
  vi.spyOn(console, "warn").mockImplementation(() => {});
  // jsdom has no layout: the strip is 6 px and the rail 68, on the edge of x 700-1000.
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockImplementation(function (
    this: HTMLElement,
  ) {
    return this.classList.contains("rail-strip") ? 6 : 68;
  });
  fake = new FakeTransport();
  fake.resolve("get_project_groups", createIndicatorGroupsConfig());
  fake.resolve("list_archived_projects", []);
});
afterEach(() => {
  unmount();
  unmount = () => {};
  vi.useRealTimers();
  __disposeSettingsSubscriptionsForTests();
  resetUiStoresForTests();
  document.body.replaceChildren();
  vi.restoreAllMocks();
});

async function mount(options: { side?: MainSidebarSide; autoHide?: boolean } = {}) {
  fake.resolve("get_settings", baseSettings({ autoHideGroupRail: options.autoHide ?? true }));
  const [projects, setProjects] = createSignal([PROJECT, OTHER]);
  const outside = document.createElement("button");
  document.body.append(outside);
  const view = renderWithFakeTransport(() => (
    <SidebarBody
      railProjects={projects()} railSide={options.side ?? "right"} surface="embedded"
      scrollRef={() => {}} ready={false}
    />
  ), fake);
  unmount = view.cleanup;
  await settingsStore.load();
  await vi.waitFor(() => railButtonOf("Other", "ui"));
  const body = view.root.querySelector<HTMLElement>(".sidebar-body")!;
  body.getBoundingClientRect = () =>
    ({ left: 700, right: 1000, top: 100, bottom: 800 }) as DOMRect;
  vi.useFakeTimers();
  return {
    body, setProjects, outside,
    rail: body.querySelector<HTMLElement>(".workgroup-group-rail")!,
    strip: () => body.querySelector<HTMLButtonElement>(".rail-strip"),
    looks: () => [...body.classList].filter((name) => name !== "sidebar-body"),
  };
}

const wait = (ms: number) => vi.advanceTimersByTime(ms);
const mouseTo = (clientX: number) =>
  dispatchRailPointer(document.body, "pointermove", { clientX, clientY: 400, pointerId: 9 });
/** Shows the rail with the mouse. */
const showRail = () => {
  mouseTo(997);
  wait(150);
};
const mouseFarFor = (ms: number) => {
  mouseTo(400);
  wait(ms);
};
/** A browser turns these keys into a click on the focused button; jsdom does not. */
function press(key: string): void {
  const target = document.activeElement!;
  const goesOn = target.dispatchEvent(
    new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }),
  );
  if (goesOn && key !== "Escape" && target instanceof HTMLButtonElement) target.click();
}

describe("the strip and the rail", () => {
  it("starts with the strip and without the rail, and says which it is", async () => {
    const { strip, looks } = await mount();
    expect(looks()).toEqual(["rail-auto"]);
    expect(strip()?.getAttribute("aria-label")).toBe("Show groups");
    expect(strip()?.getAttribute("aria-expanded")).toBe("false");
    showRail();
    expect(looks()).toEqual(["rail-auto", "rail-out"]);
    expect(strip()?.getAttribute("aria-expanded")).toBe("true");
    mouseFarFor(300);
    expect(looks()).toEqual(["rail-auto"]);
  });

  it.each([["left", 703, 997], ["right", 997, 703]] as const)(
    "puts the strip and its zone on the %s, and the strip before the rail",
    async (side, near, opposite) => {
      const { body, strip, rail, looks } = await mount({ side });
      const list = body.querySelector(".sidebar-segment")!;
      expect(strip()?.nextElementSibling).toBe(rail);
      expect([...body.children].indexOf(list)).toBe(side === "left" ? 2 : 0);
      mouseTo(opposite);
      wait(1000);
      expect(looks()).toEqual(["rail-auto"]);
      mouseTo(near);
      wait(150);
      expect(looks()).toContain("rail-out");
    },
  );

  it("is today's rail when the option is off", async () => {
    const { body, rail, strip, looks } = await mount({ autoHide: false });
    expect(strip()).toBeNull();
    expect([...body.children].map((child) => child.className)).toEqual([
      "sidebar-segment", rail.className,
    ]);
    showRail();
    expect(looks()).toEqual([]);
    click(byTestId("workgroupGroups.rail.archive")!);
    expect(looks()).toEqual([]);
  });

  it("does not hide when the settings are read again without a change", async () => {
    const { looks } = await mount();
    showRail();
    // A new object with the same values, as every read gives.
    fake.resolve("get_settings", baseSettings({ autoHideGroupRail: true }));
    await settingsStore.load();
    expect(looks()).toContain("rail-out");
  });

  it("follows the option as soon as it is saved", async () => {
    const { strip, looks, rail, body } = await mount();
    showRail();
    fake.resolve("get_settings", baseSettings({ autoHideGroupRail: false }));
    await settingsStore.load();
    expect(strip()).toBeNull();
    expect(looks()).toEqual([]);
    expect(body.contains(rail)).toBe(true);
  });

  it.each(["out", "hidden"])("leaves the rail in compact mode when it was %s", async (was) => {
    registerCompactHostForTests();
    const { body, rail, strip, looks } = await mount();
    if (was === "out") showRail();
    setSidebarCompactMode(true);
    expect(looks()).toEqual([]);
    expect(strip()).toBeNull();
    expect(body.contains(rail)).toBe(true);
    mouseFarFor(1000);
    expect(looks()).toEqual([]);
    setSidebarCompactMode(false);
    expect(looks()).toEqual(["rail-auto"]);
    expect(strip()).not.toBeNull();
  });
});

describe("touch and keyboard", () => {
  it("comes out at once when the strip is touched, without moving the focus", async () => {
    const { strip, looks, rail } = await mount();
    strip()!.dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 1 }));
    expect(looks()).toContain("rail-out");
    expect(rail.contains(document.activeElement)).toBe(false);
  });

  it.each([["Enter", "Enter"], ["Space", " "]])(
    "comes out at once with %s, and moves the focus to its first button", async (_name, key) => {
      const { strip, looks, rail } = await mount();
      strip()!.focus();
      press(key);
      expect(looks()).toContain("rail-out");
      expect(document.activeElement).toBe(rail.querySelector("button"));
    },
  );

  it("hides at once with Escape, and gives the focus back to the strip", async () => {
    const { strip, looks } = await mount();
    strip()!.focus();
    press("Enter");
    press("Escape");
    expect(looks()).toEqual(["rail-auto"]);
    expect(document.activeElement).toBe(strip());
  });

  it("takes the focus with Escape only when nothing else has it", async () => {
    const { strip, looks, outside } = await mount();
    showRail();
    outside.focus();
    press("Escape");
    expect(looks()).toEqual(["rail-auto"]);
    expect(document.activeElement).toBe(outside);
    outside.blur();
    showRail();
    press("Escape");
    expect(document.activeElement).toBe(strip());
  });

  it("keeps the focus on the strip when the mouse hides the rail", async () => {
    const { strip, looks } = await mount();
    strip()!.focus();
    press("Enter");
    mouseFarFor(300);
    expect(looks()).toEqual(["rail-auto"]);
    expect(document.activeElement).toBe(strip());
  });

  it("hides at once when something outside is pressed, not the rail", async () => {
    const { looks, outside, rail, strip } = await mount();
    showRail();
    dispatchRailPointer(rail, "pointerdown");
    dispatchRailPointer(strip()!, "pointerdown");
    expect(looks()).toContain("rail-out");
    dispatchRailPointer(outside, "pointerdown");
    expect(looks()).toEqual(["rail-auto"]);
  });

  it("hides at once when the focus leaves it, and lets it go", async () => {
    const { strip, looks, outside } = await mount();
    strip()!.focus();
    press("Enter");
    railButtonOf("Project", "ui").focus();
    strip()!.focus();
    expect(looks()).toContain("rail-out");
    outside.focus();
    expect(looks()).toEqual(["rail-auto"]);
    expect(document.activeElement).toBe(outside);
  });

  it("stays out when the window loses the focus", async () => {
    const { strip, looks } = await mount();
    strip()!.focus();
    press("Enter");
    document.activeElement!.dispatchEvent(new FocusEvent("focusout", { bubbles: true }));
    expect(looks()).toContain("rail-out");
  });

  it("stays out when a group is chosen, until the mouse goes away", async () => {
    const { looks } = await mount();
    showRail();
    click(railButtonOf("Project", "ui"));
    expect(workgroupGroupsStore.selection(PROJECT.path)).toEqual({ kind: "group", id: "ui" });
    wait(1000);
    expect(looks()).toContain("rail-out");
    mouseFarFor(300);
    expect(looks()).toEqual(["rail-auto"]);
  });
});

describe("what keeps the rail out", () => {
  const mouseHidesItNow = (looks: () => string[]) => {
    wait(299);
    expect(looks()).toContain("rail-out");
    wait(1);
    expect(looks()).toEqual(["rail-auto"]);
  };

  /** Gives the two groups of `Project` a height, so that a drop below the second moves the first. */
  function groupsWithHeight(): HTMLElement {
    const place = (element: Element, top: number, height: number) => {
      element.getBoundingClientRect = () => ({ top, height, bottom: top + height }) as DOMRect;
    };
    const [ui, rust] = ["ui", "rust"].map((key) => railButtonOf("Project", key));
    place(byTestId("workgroupGroups.rail.Project")!, 100, 200);
    place(ui, 110, 30);
    place(rust, 150, 30);
    return ui;
  }

  it("a drag, while it arms, moves and saves", async () => {
    let saved = (): void => {};
    fake.onInvoke("update_project_groups", (args) => new Promise((resolve) => {
      saved = () => resolve(args.config);
    }));
    const { looks } = await mount();
    showRail();
    const ui = groupsWithHeight();
    dispatchRailPointer(ui, "pointerdown", { clientX: 960, clientY: 120 });
    mouseFarFor(1999);
    expect(ui.className).toContain("reorder-arming");
    expect(looks()).toContain("rail-out");
    wait(5000);
    expect(ui.className).toContain("reorder-dragging");
    expect(looks()).toContain("rail-out");
    dispatchRailPointer(ui, "pointerup", { clientX: 400, clientY: 190 });
    mouseFarFor(5000);
    expect(fake.callsFor("update_project_groups")).toHaveLength(1);
    expect(looks()).toContain("rail-out");
    saved();
    await vi.waitFor(() => expect(railHeldBy("drag")).toBe(false));
    // `waitFor` moves the clock on each of its tries, so the exact wait starts again here.
    mouseTo(997);
    mouseTo(400);
    mouseHidesItNow(looks);
  });

  it("a drag in one project while another project goes away", async () => {
    const { looks, setProjects } = await mount();
    showRail();
    dispatchRailPointer(groupsWithHeight(), "pointerdown", { clientX: 960, clientY: 120 });
    setProjects([PROJECT]);
    expect(byTestId("workgroupGroups.rail.Other")).toBeNull();
    mouseFarFor(5000);
    expect(looks()).toContain("rail-out");
    setProjects([]);
    expect(railHeldBy()).toBe(false);
    mouseHidesItNow(looks);
  });

  it("the context menu, also when it is pressed", async () => {
    const { looks } = await mount();
    showRail();
    contextMenu(railButtonOf("Project", "ui"));
    wait(1);
    const menu = byTestId("workgroupGroups.contextMenu")!;
    // The mouse on the menu keeps the menu open.
    menu.dispatchEvent(new MouseEvent("pointerenter"));
    mouseFarFor(5000);
    dispatchRailPointer(menu, "pointerdown");
    expect(looks()).toEqual(["rail-auto", "rail-out"]);
    press("Escape");
    expect(byTestId("workgroupGroups.contextMenu")).toBeNull();
    mouseHidesItNow(looks);
  });

  const openArchived = () => { click(byTestId("workgroupGroups.rail.archive")!); };
  const openEditor = () => {
    contextMenu(railButtonOf("Project", "ui"));
    wait(1);
    click(byTestId("workgroupGroups.contextMenu.edit")!);
  };
  it.each([
    ["Archived projects", openArchived, "archivedProjects.modal"],
    ["the group editor", openEditor, "workgroupGroups.modal"],
  ])("%s, which gives up the level of the rail", async (_name, open, dialogId) => {
    const { looks, rail } = await mount();
    showRail();
    open();
    const dialog = byTestId(dialogId)!;
    expect(rail.contains(dialog)).toBe(true);
    mouseFarFor(5000);
    expect(looks()).toEqual(["rail-auto", "rail-out", "rail-dialog"]);
    click(dialog.querySelector(".modal-close")!);
    expect(looks()).toEqual(["rail-auto", "rail-out"]);
    mouseHidesItNow(looks);
  });

  it("the Escape that closes a dialog, which does not hide the rail too", async () => {
    const { looks } = await mount();
    showRail();
    openArchived();
    press("Escape");
    expect(byTestId("archivedProjects.modal")).toBeNull();
    expect(looks()).toContain("rail-out");
    press("Escape");
    expect(looks()).toEqual(["rail-auto"]);
  });

  it("nothing after the sidebar unmounts", async () => {
    await mount();
    showRail();
    openArchived();
    dispatchRailPointer(railButtonOf("Project", "ui"), "pointerdown");
    contextMenu(railButtonOf("Other", "ui"));
    expect(["drag", "menu", "dialog"].map((reason) => railHeldBy(reason as "drag")))
      .toEqual([true, true, true]);
    unmount();
    unmount = () => {};
    expect(railHeldBy()).toBe(false);
  });
});

describe("auto-hide-rail.css", () => {
  const sheet = new URL("../styles/auto-hide-rail.css", moduleUrl);
  const rules = () => scanSheet(sheet);
  const RAIL = ".workgroup-group-rail";
  const HIDDEN = `.sidebar-body.rail-auto ${RAIL}`;
  const HIDDEN_LEFT = `.sidebar-body.rail-auto[data-rail-side="left"] ${RAIL}`;
  const OUT = `.sidebar-body.rail-auto.rail-out[data-rail-side] ${RAIL}`;
  /** The body of the only rule for `selector` that comes after `query`. */
  const inMedia = (query: string, selector: string) => {
    const at = readFileSync(sheet, "utf8").indexOf(query);
    expect(at).toBeGreaterThan(0);
    return soleRuleBody(rules().filter((rule) => rule.index > at), selector);
  };
  const outsideMedia = (selector: string) => {
    const at = readFileSync(sheet, "utf8").indexOf("@media");
    return soleRuleBody(rules().filter((rule) => rule.index < at), selector);
  };

  it("is loaded, and changes nothing without the strip or `rail-auto`", () => {
    const all = readFileSync(new URL("../styles/sidebar-all.css", moduleUrl), "utf8");
    expect(all).toContain('@import "./auto-hide-rail.css";');
    const others = rules().flatMap((rule) => rule.selectors)
      .filter((selector) => !/\.rail-(auto|strip)/.test(selector));
    expect(others).toEqual([]);
  });

  it("takes only the strip from the width of the list, hidden or out", () => {
    expect(declValue(outsideMedia(".rail-strip"), "flex")).toBe("0 0 6px");
    expect(declValue(inMedia("(pointer: coarse)", ".rail-strip"), "flex-basis")).toBe("16px");
    expect(declValue(outsideMedia(HIDDEN), "position")).toBe("absolute");
    expect(declProps(outsideMedia(OUT)).sort())
      .toEqual(["box-shadow", "transform", "transition", "visibility"]);
  });

  it("hides it past its own edge and out of reach of the focus", () => {
    const hidden = outsideMedia(HIDDEN);
    expect(declValue(hidden, "visibility")).toBe("hidden");
    expect(declValue(hidden, "right")).toBe("0");
    expect(declValue(hidden, "transform")).toBe("translateX(100%)");
    const left = outsideMedia(HIDDEN_LEFT);
    expect([declValue(left, "right"), declValue(left, "left")]).toEqual(["auto", "0"]);
    expect(declValue(left, "transform")).toBe("translateX(-100%)");
    expect(declValue(outsideMedia(".sidebar-body.rail-auto"), "overflow")).toBe("hidden");
  });

  it("brings it out in 140 ms, focusable at once, or without a move if asked", () => {
    const out = outsideMedia(OUT);
    expect(declValue(out, "visibility")).toBe("visible");
    expect(declValue(out, "transition")).toBe("transform 140ms ease-out");
    for (const selector of [HIDDEN, OUT]) {
      const still = inMedia("(prefers-reduced-motion: reduce)", selector);
      expect(declValue(still, "transition")).toBe("none");
    }
  });

  it("lets the dialogs of the rail cover the whole window", () => {
    expect(declValue(outsideMedia(OUT), "transform")).toBe("none");
    const dialog = outsideMedia(`.sidebar-body.rail-auto.rail-dialog ${RAIL}`);
    expect(declValue(dialog, "z-index")).toBe("auto");
    // Above the project headers of the list, below the menus of the action bar.
    const level = Number(declValue(outsideMedia(HIDDEN), "z-index"));
    expect(level).toBeGreaterThan(22);
    expect(level).toBeLessThan(100);
  });
});
