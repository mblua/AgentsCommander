// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  click,
  contextMenu,
  renderWithFakeTransport,
  resetUiStoresForTests,
  waitFor,
} from "../../shared/testing/ui-harness";
import { defaultNonStop, workgroupGroupsStore } from "../stores/workgroup-groups";
import RoomGroupRail from "./RoomGroupRail";
import {
  createIndicatorGroupsConfig,
  createRailProject,
  createRailRoom,
} from "./room-group-rail-fixtures";

const targets = [
  "projectLabel.Project",
  "button.ui",
  "button.nonstop",
  "favoriteButton.Project.ui",
];

function find(id: string) {
  return document.querySelector<HTMLElement>(`[data-ac-testid="workgroupGroups.${id}"]`);
}

function target(id: string) {
  const element = find(id);
  if (!element) throw new Error(`Missing rail element ${id}`);
  return element;
}

function open(id = "button.ui") {
  contextMenu(target(id));
  return target("contextMenu");
}

function trackMenuListeners() {
  const added = vi.spyOn(window, "addEventListener");
  const removed = vi.spyOn(window, "removeEventListener");
  return (registrations: number, removals: number) => {
    for (const type of ["click", "contextmenu", "keydown"]) {
      const starts = added.mock.calls.filter(([event]) => event === type);
      // Unmount also removes the rail's pre-existing keyboard listener.
      const stops = removed.mock.calls.filter(([event, listener]) =>
        event === type && starts.some(([, registered]) => registered === listener)
      );
      expect(starts).toHaveLength(registrations);
      expect(stops).toHaveLength(removals);
      stops.forEach(([, listener], index) => expect(listener).toBe(starts[index][1]));
    }
  };
}

describe("RoomGroupRail context menu lifetime", () => {
  const project = createRailProject([createRailRoom("wg-1-dev-team")]);
  let fake: FakeTransport;
  let cleanup: (() => void) | undefined;

  beforeEach(async () => {
    resetUiStoresForTests();
    fake = new FakeTransport();
    const config = createIndicatorGroupsConfig({ nonStop: { ...defaultNonStop(), show: true } });
    config.groups[0].favorite = true;
    fake.resolve("get_project_groups", config);
    fake.onInvoke("update_project_groups", args => args.config);
    cleanup = renderWithFakeTransport(() => <RoomGroupRail projects={[project]} />, fake).cleanup;
    await waitFor(() => targets.forEach(id => expect(find(id)).not.toBeNull()));
    vi.useFakeTimers();
  });

  afterEach(() => {
    cleanup?.();
    cleanup = undefined;
    vi.restoreAllMocks();
    vi.useRealTimers();
    resetUiStoresForTests();
  });

  function expectAutoClose() {
    vi.advanceTimersByTime(1499);
    expect(find("contextMenu")).not.toBeNull();
    vi.advanceTimersByTime(1);
    expect(find("contextMenu")).toBeNull();
    expect(find("modal")).toBeNull();
    expect(fake.callsFor("update_project_groups")).toHaveLength(0);
    expect(vi.getTimerCount()).toBe(0);
  }

  it.each(targets)("closes %s without pointer entry or a window click", id => {
    const listeners = trackMenuListeners();
    open(id);
    expectAutoClose();
    listeners(1, 1);
    vi.advanceTimersByTime(3100);
    listeners(1, 1);
  });

  it("stays open under a stationary pointer until the pointer leaves", () => {
    const menu = open();
    const matches = vi.spyOn(menu, "matches").mockReturnValue(true);
    vi.advanceTimersByTime(3100);
    expect(matches).toHaveBeenCalledWith(":hover");
    expect(find("contextMenu")).toBe(menu);
    matches.mockRestore();
    menu.dispatchEvent(new Event("pointerleave"));
    expectAutoClose();
  });

  it("cancels on early entry and counts only continuous time outside the menu", () => {
    const menu = open();
    menu.dispatchEvent(new Event("pointerenter"));
    target("contextMenu.edit").dispatchEvent(new Event("pointerleave"));
    target("contextMenu.favorite").dispatchEvent(new Event("pointerenter"));
    vi.advanceTimersByTime(3100);
    expect(find("contextMenu")).toBe(menu);
    menu.dispatchEvent(new Event("pointerleave"));
    vi.advanceTimersByTime(1499);
    menu.dispatchEvent(new Event("pointerenter"));
    vi.advanceTimersByTime(2);
    expect(find("contextMenu")).toBe(menu);
    menu.dispatchEvent(new Event("pointerleave"));
    expectAutoClose();
  });

  it("registers only the replacement menu when reopened immediately", () => {
    const listeners = trackMenuListeners();
    open();
    open("projectLabel.Project");
    expect(vi.getTimerCount()).toBe(2);
    vi.advanceTimersByTime(0);
    listeners(1, 0);
    expect(target("contextMenu").textContent?.trim()).toBe("Edit");
    expectAutoClose();
    listeners(1, 1);
  });

  it("keeps the replacement project menu open past the group deadline", () => {
    const listeners = trackMenuListeners();
    open();
    vi.advanceTimersByTime(1000);
    listeners(1, 0);
    open("projectLabel.Project");
    expect(vi.getTimerCount()).toBe(2);
    vi.advanceTimersByTime(500);
    listeners(2, 1);
    expect(target("contextMenu").textContent?.trim()).toBe("Edit");
    vi.advanceTimersByTime(999);
    expect(find("contextMenu")).not.toBeNull();
    vi.advanceTimersByTime(1);
    expect(find("contextMenu")).toBeNull();
    listeners(2, 2);
    expect(vi.getTimerCount()).toBe(0);
  });

  describe.each(["before", "after"])("%s window registration", phase => {
    it.each(["action", "target loss", "unmount"])("cleans up on %s", reason => {
      const listeners = trackMenuListeners();
      open();
      const registered = phase === "after" ? 1 : 0;
      if (registered) vi.advanceTimersByTime(0);
      listeners(registered, 0);
      expect(vi.getTimerCount()).toBe(2 - registered);

      if (reason === "action") {
        click(target("contextMenu.favorite"));
        expect(fake.callsFor("update_project_groups")).toHaveLength(1);
      } else if (reason === "target loss") {
        const empty = createIndicatorGroupsConfig({ groups: [] });
        workgroupGroupsStore.applyExternalUpdate(project.path, empty);
      } else {
        cleanup?.();
        cleanup = undefined;
      }

      expect(find("contextMenu")).toBeNull();
      expect(vi.getTimerCount()).toBe(0);
      listeners(registered, registered);
      vi.advanceTimersByTime(3100);
      listeners(registered, registered);
    });
  });
});
