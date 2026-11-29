// @vitest-environment jsdom
import { createSignal, onCleanup, onMount, Show } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { WorkgroupGroupsConfig } from "../../shared/types";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  __disposeSettingsSubscriptionsForTests, settingsStore,
} from "../../shared/stores/settings";
import {
  click,
  contextMenu,
  renderWithFakeTransport,
  resetUiStoresForTests,
  waitFor,
} from "../../shared/testing/ui-harness";
import { exactGroupRegexForWorkgroup } from "../stores/workgroup-groups";
import RoomGroupRail from "./RoomGroupRail";
import { setLogLevel } from "../../shared/console-capture";
import { projectStore } from "../stores/project";
import {
  projectPath,
  diagnostics,
  project,
  groupsConfig,
  target,
  scopedTarget,
  railButton,
  pointer,
} from "../testing/room-group-rail-harness";

// Real Portal/Solid dispatch with a ProjectPanel-style peer window menu owner.
describe("RoomGroupRail native menu boundary", () => {
  beforeEach(() => resetUiStoresForTests());
  afterEach(() => {
    __disposeSettingsSubscriptionsForTests();
    setLogLevel("info");
    resetUiStoresForTests();
    document.body.replaceChildren();
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  function PeerMenu() {
    const [open, setOpen] = createSignal(true);
    onMount(() => {
      const dismiss = (event: Event) => {
        if (event instanceof KeyboardEvent && event.key !== "Escape") return;
        setOpen(false);
      };
      window.addEventListener("click", dismiss);
      window.addEventListener("contextmenu", dismiss);
      window.addEventListener("keydown", dismiss);
      onCleanup(() => {
        window.removeEventListener("click", dismiss);
        window.removeEventListener("contextmenu", dismiss);
        window.removeEventListener("keydown", dismiss);
      });
    });
    return <Show when={open()}><div data-peer-menu="open">Peer menu</div></Show>;
  }

  function mountBoundaryRail(favorited = false) {
    const fake = new FakeTransport();
    fake.resolve("get_project_groups", groupsConfig({ groups: [
      { id: "ui", name: "UI", regex: exactGroupRegexForWorkgroup("wg-1-dev-team"), favorite: favorited },
      { id: "rust", name: "Rust", regex: exactGroupRegexForWorkgroup("wg-2-rust-team") },
    ] }));
    fake.onInvoke("update_project_groups", args => args.config);
    fake.resolve("open_project", { path: projectPath });
    fake.resolve("discover_project", { ...project(), workgroups: [] });
    fake.resolve("append_rail_diagnostic", null);
    const rendered = renderWithFakeTransport(() => <><RoomGroupRail projects={[project()]} /><PeerMenu /></>, fake);
    return { fake, rendered };
  }

  const peerOpen = () => document.querySelector('[data-peer-menu="open"]') !== null;
  const menu = () => target<HTMLDivElement>("workgroupGroups.contextMenu");
  const settleRegistration = () => new Promise<void>(resolve => setTimeout(resolve, 0));
  async function openBoundaryMenu(button: Element) {
    contextMenu(button);
    await waitFor(() => expect(menu()).toBeTruthy());
    await settleRegistration(); // Await existing registration; do not change its timer.
  }

  it("keeps padding clicks inside while native document/capture diagnostics remain eligible", async () => {
    const capture = vi.fn();
    const bubble = vi.fn();
    let rendered: ReturnType<typeof renderWithFakeTransport> | undefined;
    document.addEventListener("click", capture, true);
    document.addEventListener("click", bubble, false);
    try {
      setLogLevel("debug");
      const mounted = mountBoundaryRail();
      rendered = mounted.rendered;
      await projectStore.loadProject(projectPath);
      await waitFor(() => expect(railButton("Project", "ui")).toBeTruthy());
      const button = railButton("Project", "ui");
      pointer(button, "pointerdown");
      await openBoundaryMenu(button);
      const original = menu();
      mounted.fake.clearCalls();
      click(original);
      expect(menu()).toBe(original);
      expect(peerOpen()).toBe(true);
      expect(capture).toHaveBeenCalledTimes(1);
      expect(bubble).toHaveBeenCalledTimes(1);
      expect(diagnostics(mounted.fake).filter(record => record.event === "click")).toHaveLength(1);
      expect(diagnostics(mounted.fake).find(record => record.event === "click")?.originalNodeId).toBeTypeOf("number");
      click(document.body);
      expect(document.querySelector('[data-ac-testid="workgroupGroups.contextMenu"]')).toBeNull();
      expect(peerOpen()).toBe(false);
    } finally {
      rendered?.cleanup();
      document.removeEventListener("click", capture, true);
      document.removeEventListener("click", bubble, false);
    }
  });

  it.each([
    ["edit", false, false], ["favorite", false, false], ["favorite", true, false],
    ["edit", false, true], ["favorite", false, true], ["favorite", true, true],
  ] as const)("executes %s (favorited=%s, replacement=%s) once and preserves the peer through node removal", async (action, favorited, replacement) => {
    let rendered: ReturnType<typeof renderWithFakeTransport> | undefined;
    let original: HTMLDivElement | undefined;
    let replacementNode: HTMLDivElement | undefined;
    const bubble = vi.fn((event: Event) => {
      // Delegate ran; replace the menu before the native boundary inspects the original path.
      if (replacement && original && event.composedPath().includes(original)) {
        expect(original.isConnected).toBe(false);
        contextMenu(railButton("Project", "rust"));
        replacementNode = menu();
      }
    });
    document.addEventListener("click", bubble, false);
    try {
      const mounted = mountBoundaryRail(favorited);
      rendered = mounted.rendered;
      await waitFor(() => expect(railButton("Project", "ui")).toBeTruthy());
      await openBoundaryMenu(railButton("Project", "ui"));
      original = menu();
      const button = target<HTMLButtonElement>("workgroupGroups.contextMenu." + action);
      expect(button.tagName).toBe("BUTTON");
      if (action === "favorite") expect(button.textContent?.trim()).toBe(favorited ? "Unfavorite" : "Favorite");
      const activation = new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true });
      button.focus();
      expect(button.dispatchEvent(activation)).toBe(true);
      // detail=0 native activation click; jsdom does not synthesize it from keydown.
      button.click();
      await settleRegistration();
      expect(original.isConnected).toBe(false);
      expect(peerOpen()).toBe(true);
      expect(bubble).toHaveBeenCalledTimes(1);
      if (action === "edit") {
        await settingsStore.load().catch(() => {});
        expect(document.querySelectorAll('[data-ac-testid="workgroupGroups.modal"]')).toHaveLength(1);
        expect(mounted.fake.callsFor("update_project_groups")).toHaveLength(0);
      } else {
        await waitFor(() => expect(mounted.fake.callsFor("update_project_groups")).toHaveLength(1));
        expect((mounted.fake.lastCall("update_project_groups")?.args.config as WorkgroupGroupsConfig).groups[0].favorite).toBe(!favorited);
      }
      if (replacement) {
        expect(menu()).toBe(replacementNode);
        expect(replacementNode).not.toBe(original);
        original = undefined;
        click(replacementNode!);
        expect(peerOpen()).toBe(true);
      } else expect(document.querySelector('[data-ac-testid="workgroupGroups.contextMenu"]')).toBeNull();
    } finally {
      rendered?.cleanup();
      document.removeEventListener("click", bubble, false);
    }
  });

  it("keeps non-Escape keys open and closes on Escape or outside contextmenu", async () => {
    let rendered: ReturnType<typeof renderWithFakeTransport> | undefined;
    try {
      ({ rendered } = mountBoundaryRail());
      await waitFor(() => expect(railButton("Project", "ui")).toBeTruthy());
      await openBoundaryMenu(railButton("Project", "ui"));
      const original = menu();
      original.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }));
      expect(menu()).toBe(original);
      expect(peerOpen()).toBe(true);
      original.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      expect(document.querySelector('[data-ac-testid="workgroupGroups.contextMenu"]')).toBeNull();
      expect(peerOpen()).toBe(false);
      await openBoundaryMenu(railButton("Project", "ui"));
      contextMenu(document.body);
      expect(document.querySelector('[data-ac-testid="workgroupGroups.contextMenu"]')).toBeNull();
    } finally { rendered?.cleanup(); }
  });

  it("keeps rail memberships independent and removes exact callbacks across disposal/remount", async () => {
    const add = vi.spyOn(document, "addEventListener");
    const remove = vi.spyOn(document, "removeEventListener");
    const fake = new FakeTransport();
    fake.resolve("get_project_groups", groupsConfig());
    let a: ReturnType<typeof renderWithFakeTransport> | undefined;
    let b: ReturnType<typeof renderWithFakeTransport> | undefined;
    let remount: ReturnType<typeof renderWithFakeTransport> | undefined;
    try {
      a = renderWithFakeTransport(() => <RoomGroupRail projects={[project()]} />, fake);
      b = renderWithFakeTransport(() => <RoomGroupRail projects={[project()]} />, fake);
      const boundaries = () => add.mock.calls.filter(([type, , options]) => type === "click" && options === false).map(([, callback]) => callback);
      const [callbackA, callbackB] = boundaries();
      expect(boundaries()).toHaveLength(2);
      expect(callbackA).not.toBe(callbackB);
      await waitFor(() => expect(scopedTarget(b!.root, "workgroupGroups.button.ui")).toBeTruthy());
      await openBoundaryMenu(scopedTarget(a.root, "workgroupGroups.button.ui"));
      const first = menu();
      const event = new MouseEvent("click", { bubbles: true });
      const stop = vi.spyOn(event, "stopPropagation");
      first.dispatchEvent(event);
      expect(stop).toHaveBeenCalledTimes(1); // Foreign rail must not match.
      click(document.body);
      await openBoundaryMenu(scopedTarget(b.root, "workgroupGroups.button.rust"));
      const second = menu();
      expect(second).not.toBe(first);
      // Dispose the other rail just before dispatch, in the supported composition.
      a.cleanup(); a = undefined;
      expect(remove.mock.calls.filter(([type, callback, options]) => type === "click" && callback === callbackA && options === false)).toHaveLength(1);
      const secondEvent = new MouseEvent("click", { bubbles: true });
      const secondStop = vi.spyOn(secondEvent, "stopPropagation");
      second.dispatchEvent(secondEvent);
      expect(secondStop).toHaveBeenCalledTimes(1);
      click(document.body);
      await openBoundaryMenu(scopedTarget(b.root, "workgroupGroups.button.ui"));
      const reopened = menu();
      expect(reopened).not.toBe(second);
      click(reopened);
      expect(menu()).toBe(reopened);
      b.cleanup(); b = undefined;
      expect(remove.mock.calls.filter(([type, callback, options]) => type === "click" && callback === callbackB && options === false)).toHaveLength(1);
      remount = renderWithFakeTransport(() => <RoomGroupRail projects={[project()]} />, fake);
      expect(boundaries()).toHaveLength(3);
      expect(boundaries()[2]).not.toBe(callbackA);
      expect(boundaries()[2]).not.toBe(callbackB);
      await waitFor(() => expect(scopedTarget(remount!.root, "workgroupGroups.button.ui")).toBeTruthy());
      await openBoundaryMenu(scopedTarget(remount.root, "workgroupGroups.button.ui"));
      const freshEvent = new MouseEvent("click", { bubbles: true });
      const freshStop = vi.spyOn(freshEvent, "stopPropagation");
      menu().dispatchEvent(freshEvent);
      expect(freshStop).toHaveBeenCalledTimes(1);
      remount.cleanup(); remount = undefined;
      expect(remove.mock.calls.filter(([type, callback, options]) => type === "click" && callback === boundaries()[2] && options === false)).toHaveLength(1);
    } finally { remount?.cleanup(); b?.cleanup(); a?.cleanup(); }
  });
});
