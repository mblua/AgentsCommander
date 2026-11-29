// @vitest-environment jsdom
import { createSignal } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FakeTransport } from "../../shared/testing/fake-transport";
import { __disposeSettingsSubscriptionsForTests } from "../../shared/stores/settings";
import {
  click,
  input,
  renderWithFakeTransport,
  resetUiStoresForTests,
  waitFor,
} from "../../shared/testing/ui-harness";
import { sessionsStore } from "../stores/sessions";
import {
  defaultNonStop,
  exactGroupRegexForWorkgroup,
  workgroupGroupsStore,
} from "../stores/workgroup-groups";
import { entityDirNumber, entityShortLabel } from "../../shared/entity-prefix";
import RoomGroupRail from "./RoomGroupRail";
import { type ProjectState } from "../stores/project";
import {
  projectPath,
  room,
  project,
  otherProject,
  groupsConfig,
  target,
  scopedTarget,
  railButton,
  pointer,
  mockRect,
  lastUpdatedGroupIds,
  changeCheckbox,
  railButtonOrder,
  railDots,
  openGroupsEditorFrom,
  replicaSession,
  ciRepoPath,
  publishCi,
  ciProject,
  createTwoProjectRailFake,
  mountTwoProjectRail,
  createThreeGroupReorderConfig,
  mountPreparedRail,
  mountReorderRail,
  measureReorderTargets,
} from "../testing/room-group-rail-harness";

describe("RoomGroupRail", () => {
  beforeEach(() => {
    resetUiStoresForTests();
  });

  afterEach(() => {
    __disposeSettingsSubscriptionsForTests();
    resetUiStoresForTests();
    document.body.replaceChildren();
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("opens the project-scoped groups editor from the single-project label context menu", async () => {
    const { fake, rendered } = mountPreparedRail(undefined, true);
    try {
      await waitFor(() => expect(railButtonOrder()).toEqual(["all", "ungrouped", "ui", "rust"]));

      expect(target("workgroupGroups.projectLabel.Project").textContent).toBe("Project");
      expect(document.querySelector('[data-ac-testid="workgroupGroups.edit"]')).toBeNull();

      await openGroupsEditorFrom(target("workgroupGroups.projectLabel.Project"));
      changeCheckbox(target<HTMLInputElement>("workgroupGroups.toggle.showUngrouped"), false);
      click(target("workgroupGroups.save"));

      await waitFor(() => {
        const call = fake.lastCall("update_project_groups");
        expect(call?.args.path).toBe(projectPath);
        expect(call?.args.config).toMatchObject({ showUngrouped: false });
      });
    } finally {
      rendered.cleanup();
    }
  });

  it("keeps group context-menu edits isolated to the right-clicked project", async () => {
    const fake = createTwoProjectRailFake();
    fake.onInvoke("update_project_groups", (args) => args.config);

    const rendered = mountTwoProjectRail(fake);
    try {
      await waitFor(() => expect(target("workgroupGroups.rail.OtherProject")).not.toBeNull());
      const sourceRail = target<HTMLElement>("workgroupGroups.rail.Project");
      const ui = scopedTarget<HTMLElement>(sourceRail, "workgroupGroups.button.ui");

      await openGroupsEditorFrom(ui);
      changeCheckbox(target<HTMLInputElement>("workgroupGroups.toggle.showUngrouped"), false);
      click(target("workgroupGroups.save"));

      await waitFor(() => {
        const calls = fake.callsFor("update_project_groups");
        expect(calls).toHaveLength(1);
        expect(calls[0].args.path).toBe(projectPath);
        expect(calls[0].args.path).not.toBe("C:\\OtherProject");
      });
    } finally {
      rendered.cleanup();
    }
  });

  it("highlights only the active project's selected group across project rails", async () => {
    const fake = createTwoProjectRailFake();

    const rendered = mountTwoProjectRail(fake);
    try {
      await waitFor(() => {
        expect(railButton("Project", "ui")).not.toBeNull();
        expect(railButton("OtherProject", "other")).not.toBeNull();
      });

      const selectedButtons = () =>
        Array.from(document.querySelectorAll<HTMLElement>(".workgroup-group-rail-button.selected"));
      const projectAll = railButton("Project", "all");
      const otherAll = railButton("OtherProject", "all");

      await waitFor(() => {
        expect(projectAll.classList.contains("selected")).toBe(true);
        expect(otherAll.classList.contains("selected")).toBe(false);
        expect(selectedButtons()).toHaveLength(1);
      });

      click(otherAll);

      await waitFor(() => {
        expect(projectAll.classList.contains("selected")).toBe(false);
        expect(otherAll.classList.contains("selected")).toBe(true);
        expect(selectedButtons()).toHaveLength(1);
      });
    } finally {
      rendered.cleanup();
    }
  });

  it("remembers each project's selected group and shows it when the project becomes active again", async () => {
    const fake = createTwoProjectRailFake();

    const rendered = mountTwoProjectRail(fake);
    try {
      await waitFor(() => {
        expect(railButton("Project", "ui")).not.toBeNull();
        expect(railButton("OtherProject", "other")).not.toBeNull();
      });
      const projectUi = railButton("Project", "ui");
      const otherGroup = railButton("OtherProject", "other");

      click(projectUi);
      await waitFor(() => expect(projectUi.classList.contains("selected")).toBe(true));

      click(otherGroup);
      await waitFor(() => {
        expect(projectUi.classList.contains("selected")).toBe(false);
        expect(otherGroup.classList.contains("selected")).toBe(true);
      });

      workgroupGroupsStore.setActiveProject(projectPath);
      await waitFor(() => {
        expect(projectUi.classList.contains("selected")).toBe(true);
        expect(otherGroup.classList.contains("selected")).toBe(false);
      });
    } finally {
      rendered.cleanup();
    }
  });

  it("reconciles the active project when the active project is removed", async () => {
    const fake = new FakeTransport();
    fake.resolve("get_project_groups", groupsConfig());
    const [projects, setProjects] = createSignal<ProjectState[]>([project(), otherProject()]);

    const rendered = renderWithFakeTransport(() => <RoomGroupRail projects={projects()} />, fake);
    try {
      await waitFor(() => expect(railButton("OtherProject", "all")).not.toBeNull());

      click(railButton("OtherProject", "all"));
      await waitFor(() => expect(workgroupGroupsStore.isActiveProject("C:\\OtherProject")).toBe(true));

      setProjects([project()]);
      await waitFor(() => {
        expect(workgroupGroupsStore.isActiveProject(projectPath)).toBe(true);
        expect(railButton("Project", "all").classList.contains("selected")).toBe(true);
      });

      setProjects([]);
      await waitFor(() => expect(workgroupGroupsStore.activeProjectPath()).toBeNull());
    } finally {
      rendered.cleanup();
    }
  });

  it("keeps All, All plus Ungrouped, and Ungrouped-only reachable while blocking none", async () => {
    const { fake, rendered } = mountPreparedRail(undefined, true);
    try {
      await waitFor(() => expect(railButtonOrder()).toEqual(["all", "ungrouped", "ui", "rust"]));

      await openGroupsEditorFrom(target("workgroupGroups.button.all"));
      changeCheckbox(target<HTMLInputElement>("workgroupGroups.toggle.showUngrouped"), false);
      click(target("workgroupGroups.save"));

      await waitFor(() =>
        expect(fake.lastCall("update_project_groups")?.args.config).toMatchObject({
          showAll: true,
          showUngrouped: false,
        })
      );
      await waitFor(() => expect(railButtonOrder()).toEqual(["all", "ui", "rust"]));

      await openGroupsEditorFrom(target("workgroupGroups.button.all"));
      changeCheckbox(target<HTMLInputElement>("workgroupGroups.toggle.showUngrouped"), true);
      changeCheckbox(target<HTMLInputElement>("workgroupGroups.toggle.showAll"), false);
      click(target("workgroupGroups.save"));

      await waitFor(() =>
        expect(fake.lastCall("update_project_groups")?.args.config).toMatchObject({
          showAll: false,
          showUngrouped: true,
        })
      );
      await waitFor(() => expect(railButtonOrder()).toEqual(["ungrouped", "ui", "rust"]));

      await openGroupsEditorFrom(target("workgroupGroups.button.ungrouped"));
      changeCheckbox(target<HTMLInputElement>("workgroupGroups.toggle.showUngrouped"), false);
      await waitFor(() =>
        expect(target<HTMLInputElement>("workgroupGroups.toggle.showUngrouped").checked).toBe(true)
      );
      click(target("workgroupGroups.save"));

      await waitFor(() =>
        expect(fake.lastCall("update_project_groups")?.args.config).toMatchObject({
          showAll: false,
          showUngrouped: true,
        })
      );
    } finally {
      rendered.cleanup();
    }
  });

  it("renders Ungrouped immediately after All and first when All is hidden", async () => {
    const fake = new FakeTransport();
    fake.resolve("get_project_groups", groupsConfig());
    fake.onInvoke("update_project_groups", (args) => args.config);

    const rendered = renderWithFakeTransport(() => <RoomGroupRail projects={[project()]} />, fake);
    try {
      await waitFor(() => expect(railButtonOrder()).toEqual(["all", "ungrouped", "ui", "rust"]));
      click(target("workgroupGroups.button.ungrouped"));
      await Promise.resolve();
      expect(target("workgroupGroups.button.ungrouped").classList.contains("selected")).toBe(true);

      await workgroupGroupsStore.save(
        projectPath,
        groupsConfig({
          showAll: false,
          showUngrouped: true,
        })
      );

      await waitFor(() => expect(railButtonOrder()).toEqual(["ungrouped", "ui", "rust"]));
    } finally {
      rendered.cleanup();
    }
  });

  it("shows the working dot on All and on the group whose workgroup is running", async () => {
    const { rendered } = mountPreparedRail([replicaSession("wg-1-dev-team")]);
    try {
      await waitFor(() => expect(railButtonOrder()).toEqual(["all", "ungrouped", "ui", "rust"]));
      await waitFor(() => expect(railDots()).toEqual(["all", "ui"]));

      // Same visual language as session/replica rows: the standard blue
      // running dot, rendered on the counter line.
      const dot = target<HTMLElement>("workgroupGroups.dot.ui");
      expect(dot.classList.contains("session-item-status")).toBe(true);
      expect(dot.classList.contains("running")).toBe(true);
      // Dot condition matches the counter's X definition.
      expect(target("workgroupGroups.button.all").textContent).toContain("1/3");
      expect(target("workgroupGroups.button.ui").textContent).toContain("1/1");
      expect(target("workgroupGroups.button.rust").textContent).toContain("0/1");
    } finally {
      rendered.cleanup();
    }
  });

  it("shows the working dot on Ungrouped when an ungrouped workgroup is running", async () => {
    const { rendered } = mountPreparedRail([replicaSession("wg-3-docs-team")]);
    try {
      await waitFor(() => expect(railButtonOrder()).toEqual(["all", "ungrouped", "ui", "rust"]));
      await waitFor(() => expect(railDots()).toEqual(["all", "ungrouped"]));
    } finally {
      rendered.cleanup();
    }
  });

  it("keeps every dot off for waiting/pending agents, matching the counter", async () => {
    const fake = new FakeTransport();
    fake.resolve("get_project_groups", groupsConfig());
    sessionsStore.setSessions([
      replicaSession("wg-1-dev-team", { waitingForInput: true }),
      replicaSession("wg-2-rust-team", { pendingReview: true }),
    ]);

    const rendered = renderWithFakeTransport(() => <RoomGroupRail projects={[project()]} />, fake);
    try {
      await waitFor(() => expect(railButtonOrder()).toEqual(["all", "ungrouped", "ui", "rust"]));
      expect(railDots()).toEqual([]);
      expect(target("workgroupGroups.button.all").textContent).toContain("0/3");
    } finally {
      rendered.cleanup();
    }
  });

  it("focuses and selects the new row's name input after Add group", async () => {
    const fake = new FakeTransport();
    fake.resolve("get_project_groups", groupsConfig());

    const rendered = renderWithFakeTransport(() => <RoomGroupRail projects={[project()]} />, fake);
    try {
      await waitFor(() => expect(railButtonOrder()).toEqual(["all", "ungrouped", "ui", "rust"]));

      await openGroupsEditorFrom(target("workgroupGroups.button.ui"));
      click(target("workgroupGroups.add"));

      let added!: HTMLInputElement;
      await waitFor(() => {
        const inputs = document.querySelectorAll<HTMLInputElement>(".workgroup-group-name-input");
        added = inputs[inputs.length - 1];
        expect(added.value).toBe("Group 3");
        expect(document.activeElement).toBe(added);
        // Pre-filled name is selected so typing replaces it.
        expect(added.selectionStart).toBe(0);
        expect(added.selectionEnd).toBe("Group 3".length);
      });

      // Typing must not drop focus: <Index> keeps the row's DOM stable while
      // updateGroup replaces the row object per keystroke (the keyed-row trap).
      input(added, "B");
      input(added, "Ba");
      await waitFor(() => {
        expect(added.isConnected).toBe(true);
        expect(document.activeElement).toBe(added);
        expect(added.value).toBe("Ba");
      });
    } finally {
      rendered.cleanup();
    }
  });

  it("pins the Non-stop button after Ungrouped with the live counter + running dot", async () => {
    const fake = new FakeTransport();
    fake.resolve(
      "get_project_groups",
      groupsConfig({
        nonStop: { ...defaultNonStop(), show: true, regex: exactGroupRegexForWorkgroup("wg-1-dev-team") },
      })
    );
    fake.onInvoke("update_project_groups", (args) => args.config);
    // wg-1 is working (running session) -> counter 1/1 + dot.
    sessionsStore.setSessions([replicaSession("wg-1-dev-team")]);

    const rendered = renderWithFakeTransport(() => <RoomGroupRail projects={[project()]} />, fake);
    try {
      await waitFor(() =>
        expect(railButtonOrder()).toEqual(["all", "ungrouped", "nonstop", "ui", "rust"])
      );
      expect(target("workgroupGroups.button.nonstop").textContent).toContain("1/1");
      expect(railDots()).toContain("nonstop");
    } finally {
      rendered.cleanup();
    }
  });

  it("hides the Non-stop button when show=false", async () => {
    const fake = new FakeTransport();
    fake.resolve("get_project_groups", groupsConfig({ nonStop: { ...defaultNonStop(), show: false } }));
    fake.onInvoke("update_project_groups", (args) => args.config);

    const rendered = renderWithFakeTransport(() => <RoomGroupRail projects={[project()]} />, fake);
    try {
      await waitFor(() => expect(railButtonOrder()).toEqual(["all", "ungrouped", "ui", "rust"]));
      expect(document.querySelector('[data-ac-testid="workgroupGroups.button.nonstop"]')).toBeNull();
    } finally {
      rendered.cleanup();
    }
  });

  it("excludes Alert me!-only rooms from the Ungrouped counter", async () => {
    const fake = new FakeTransport();
    fake.resolve(
      "get_project_groups",
      groupsConfig({
        groups: [{ id: "ui", name: "UI", regex: exactGroupRegexForWorkgroup("wg-1-dev-team") }],
        nonStop: {
          ...defaultNonStop(),
          show: true,
          regex: exactGroupRegexForWorkgroup("wg-2-rust-team"),
        },
      })
    );
    fake.onInvoke("update_project_groups", (args) => args.config);

    const rendered = renderWithFakeTransport(() => <RoomGroupRail projects={[project()]} />, fake);
    try {
      await waitFor(() =>
        expect(railButtonOrder()).toEqual(["all", "ungrouped", "nonstop", "ui"])
      );
      // wg-3 only: wg-1 is in UI and wg-2 is Alert me!-only.
      expect(target("workgroupGroups.button.ungrouped").textContent).toContain("0/1");
      expect(target("workgroupGroups.button.nonstop").textContent).toContain("0/1");
    } finally {
      rendered.cleanup();
    }
  });

  it("keeps a hidden Alert me!-only room out of Ungrouped", async () => {
    const fake = new FakeTransport();
    fake.resolve(
      "get_project_groups",
      groupsConfig({
        groups: [{ id: "ui", name: "UI", regex: exactGroupRegexForWorkgroup("wg-1-dev-team") }],
        nonStop: {
          ...defaultNonStop(),
          show: false,
          regex: exactGroupRegexForWorkgroup("wg-2-rust-team"),
        },
      })
    );
    fake.onInvoke("update_project_groups", (args) => args.config);

    const rendered = renderWithFakeTransport(() => <RoomGroupRail projects={[project()]} />, fake);
    try {
      // Mirrors the panel's locked `hidden_alert_me_match_stays_excluded_from_ungrouped`.
      await waitFor(() => expect(railButtonOrder()).toEqual(["all", "ungrouped", "ui"]));
      expect(target("workgroupGroups.button.ungrouped").textContent).toContain("0/1");
    } finally {
      rendered.cleanup();
    }
  });

  it("keeps quick click selection behavior and does not persist reorder before the hold threshold", async () => {
    const fake = new FakeTransport();
    fake.onInvoke("update_project_groups", (args) => args.config);

    const { rendered } = mountReorderRail(groupsConfig(), fake);
    try {
      await waitFor(() => expect(railButtonOrder()).toEqual(["all", "ungrouped", "ui", "rust"]));
      const ui = target<HTMLElement>("workgroupGroups.button.ui");

      vi.useFakeTimers();
      pointer(ui, "pointerdown", { clientY: 100 });
      vi.advanceTimersByTime(1999);
      pointer(ui, "pointerup", { clientY: 100 });
      vi.useRealTimers();
      click(ui);
      await Promise.resolve();

      expect(fake.callsFor("update_project_groups")).toHaveLength(0);
      expect(ui.classList.contains("selected")).toBe(true);
    } finally {
      rendered.cleanup();
    }
  });

  it("long-press drags a user group to a new user-group position and persists the order", async () => {
    const fake = new FakeTransport();
    fake.onInvoke("update_project_groups", (args) => args.config);

    const { rendered } = mountReorderRail(groupsConfig(), fake);
    try {
      const { ui } = await measureReorderTargets();

      vi.useFakeTimers();
      pointer(ui, "pointerdown", { clientY: 90 });
      vi.advanceTimersByTime(2000);
      pointer(ui, "pointermove", { clientY: 150 });
      pointer(ui, "pointerup", { clientY: 150 });
      vi.useRealTimers();

      await waitFor(() => expect(lastUpdatedGroupIds(fake)).toEqual(["rust", "ui"]));
      await waitFor(() => expect(railButtonOrder()).toEqual(["all", "ungrouped", "rust", "ui"]));
      expect(target("workgroupGroups.button.all").classList.contains("selected")).toBe(true);

      click(target("workgroupGroups.button.ui"));
      await Promise.resolve();
      expect(target("workgroupGroups.button.all").classList.contains("selected")).toBe(true);

      const movedUi = target<HTMLElement>("workgroupGroups.button.ui");
      pointer(movedUi, "pointerdown", { clientY: 150 });
      pointer(movedUi, "pointerup", { clientY: 150 });
      click(movedUi);
      await Promise.resolve();
      expect(target("workgroupGroups.button.ui").classList.contains("selected")).toBe(true);
    } finally {
      rendered.cleanup();
    }
  });

  it("long-press drags a middle user group to the top of the user-group segment", async () => {
    const fake = new FakeTransport();
    const config = createThreeGroupReorderConfig();
    fake.onInvoke("update_project_groups", (args) => args.config);

    const { rendered } = mountReorderRail(config, fake);
    try {
      const { rust } = await measureReorderTargets(true);

      vi.useFakeTimers();
      pointer(rust, "pointerdown", { clientY: 124 });
      vi.advanceTimersByTime(2000);
      pointer(rust, "pointermove", { clientY: 84 });
      pointer(rust, "pointerup", { clientY: 84 });
      vi.useRealTimers();

      await waitFor(() => expect(lastUpdatedGroupIds(fake)).toEqual(["rust", "ui", "docs"]));
    } finally {
      rendered.cleanup();
    }
  });

  it("continues a long-press drag through window movement after pointer capture is lost", async () => {
    const fake = new FakeTransport();
    const config = createThreeGroupReorderConfig();
    fake.onInvoke("update_project_groups", (args) => args.config);

    const { rendered } = mountReorderRail(config, fake);
    try {
      const { docs } = await measureReorderTargets(true);

      vi.useFakeTimers();
      pointer(docs, "pointerdown", { clientY: 158 });
      vi.advanceTimersByTime(2000);
      pointer(docs, "lostpointercapture", { clientY: 158 });
      pointer(window, "pointermove", { clientY: 84 });
      await waitFor(() => expect(railButtonOrder()).toEqual(["all", "ungrouped", "docs", "ui", "rust"]));
      pointer(window, "pointerup", { clientY: 84 });
      vi.useRealTimers();

      await waitFor(() => expect(lastUpdatedGroupIds(fake)).toEqual(["docs", "ui", "rust"]));
      await waitFor(() => expect(railButtonOrder()).toEqual(["all", "ungrouped", "docs", "ui", "rust"]));
    } finally {
      rendered.cleanup();
    }
  });

  it("persists an already-previewed reorder when pointer capture is lost before release", async () => {
    const fake = new FakeTransport();
    const config = createThreeGroupReorderConfig();
    fake.onInvoke("update_project_groups", (args) => args.config);

    const { rendered } = mountReorderRail(config, fake);
    try {
      const { docs } = await measureReorderTargets(true);

      vi.useFakeTimers();
      pointer(docs, "pointerdown", { clientY: 158 });
      vi.advanceTimersByTime(2000);
      pointer(docs, "pointermove", { clientY: 84 });
      await waitFor(() => expect(railButtonOrder()).toEqual(["all", "ungrouped", "docs", "ui", "rust"]));
      pointer(docs, "lostpointercapture", { clientY: 84 });
      pointer(window, "pointerup", { clientY: 84 });
      vi.useRealTimers();

      await waitFor(() => expect(lastUpdatedGroupIds(fake)).toEqual(["docs", "ui", "rust"]));
      await waitFor(() => expect(railButtonOrder()).toEqual(["all", "ungrouped", "docs", "ui", "rust"]));
    } finally {
      rendered.cleanup();
    }
  });

  it("reverts preview order, preserves selection, and surfaces the rail error when reorder save fails", async () => {
    const unhandled: unknown[] = [];
    const onUnhandled = (event: PromiseRejectionEvent) => {
      unhandled.push(event.reason);
      event.preventDefault();
    };

    const fake = new FakeTransport();
    fake.reject("update_project_groups", "disk denied");

    let rendered: ReturnType<typeof renderWithFakeTransport> | undefined;
    try {
      window.addEventListener("unhandledrejection", onUnhandled);
      ({ rendered } = mountReorderRail(groupsConfig(), fake));
      const { ui } = await measureReorderTargets();

      vi.useFakeTimers();
      pointer(ui, "pointerdown", { clientY: 90 });
      vi.advanceTimersByTime(2000);
      pointer(ui, "pointermove", { clientY: 150 });
      pointer(ui, "pointerup", { clientY: 150 });
      vi.useRealTimers();
      await Promise.resolve();
      await Promise.resolve();

      await waitFor(() => {
        const error = document.querySelector<HTMLElement>(".workgroup-group-rail-error");
        expect(error?.title).toContain("disk denied");
      });
      expect(railButtonOrder()).toEqual(["all", "ungrouped", "ui", "rust"]);
      expect(target("workgroupGroups.button.all").classList.contains("selected")).toBe(true);
      expect(unhandled).toEqual([]);
    } finally {
      window.removeEventListener("unhandledrejection", onUnhandled);
      rendered?.cleanup();
    }
  });

  it("cancels a long-press drag on Escape without persisting", async () => {
    const fake = new FakeTransport();
    fake.onInvoke("update_project_groups", (args) => args.config);

    const { rendered } = mountReorderRail(groupsConfig(), fake);
    try {
      await waitFor(() => expect(railButtonOrder()).toEqual(["all", "ungrouped", "ui", "rust"]));
      const ui = target<HTMLElement>("workgroupGroups.button.ui");
      vi.useFakeTimers();
      pointer(ui, "pointerdown", { clientY: 90 });
      vi.advanceTimersByTime(2000);
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      pointer(ui, "pointerup", { clientY: 150 });
      vi.useRealTimers();
      await Promise.resolve();

      expect(fake.callsFor("update_project_groups")).toHaveLength(0);
      expect(railButtonOrder()).toEqual(["all", "ungrouped", "ui", "rust"]);

      click(ui);
      await Promise.resolve();
      expect(target("workgroupGroups.button.all").classList.contains("selected")).toBe(true);

      pointer(ui, "pointerdown", { clientY: 90 });
      pointer(ui, "pointerup", { clientY: 90 });
      click(ui);
      await Promise.resolve();
      expect(ui.classList.contains("selected")).toBe(true);
    } finally {
      rendered.cleanup();
    }
  });

  it("does not persist a reorder when the drop leaves the source project section", async () => {
    const fake = createTwoProjectRailFake();
    fake.onInvoke("update_project_groups", (args) => args.config);

    const rendered = mountTwoProjectRail(fake);
    try {
      await waitFor(() => expect(target("workgroupGroups.rail.OtherProject")).not.toBeNull());
      const sourceRail = target<HTMLElement>("workgroupGroups.rail.Project");
      const ui = scopedTarget<HTMLElement>(sourceRail, "workgroupGroups.button.ui");
      mockRect(sourceRail, 0, 160);
      mockRect(ui, 80);

      vi.useFakeTimers();
      pointer(ui, "pointerdown", { clientY: 90 });
      vi.advanceTimersByTime(2000);
      pointer(ui, "pointermove", { clientY: 260 });
      pointer(ui, "pointerup", { clientY: 260 });
      vi.useRealTimers();
      await Promise.resolve();

      expect(fake.callsFor("update_project_groups")).toHaveLength(0);
    } finally {
      rendered.cleanup();
    }
  });
});

// Section 9.1 frontend tests / section 15.4. F4 (`RoomGroupRail.tsx:67`,
// `roomNumber`, the rail SORT KEY) and F5 (`:72`, `roomTooltipLabel`, the visible
// tooltip row). Left unrewired, F4 collapses every Room to
// `Number.MAX_SAFE_INTEGER` and sorts it last, and F5 shows the raw directory
// name instead of a short label. Neither fails loudly, which is why they get a
// rendering test and not just a helper test.
//
// The legacy `wg-*` projects above are deliberately untouched (Rule P2): the
// label is an IDENTITY, so decision D7 requires a Room to read ROOM1 and a
// legacy Workgroup to keep reading WG1 in the very same rail.
describe("RoomGroupRail, Rooms", () => {
  beforeEach(() => {
    resetUiStoresForTests();
  });

  afterEach(() => {
    resetUiStoresForTests();
    document.body.replaceChildren();
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  function mixedProject(): ProjectState {
    return {
      path: projectPath,
      folderName: "Project",
      // A mixed root: a Room and a legacy Workgroup, plus a second Room at a
      // higher slot so the sort key is actually exercised.
      workgroups: [room("room-2-rust-team"), room("wg-1-dev-team"), room("room-1-dev-team")],
      agents: [],
      teams: [],
      loops: [],
      contextTemplateUpdates: [],
    };
  }

  it("F5 labels a Room ROOM1 and a legacy Workgroup WG1 in the same tooltip", async () => {
    const fake = new FakeTransport();
    fake.resolve("get_project_groups", groupsConfig({ groups: [] }));
    fake.onInvoke("update_project_groups", (args) => args.config);
    sessionsStore.setSessions([
      replicaSession("room-1-dev-team"),
      replicaSession("wg-1-dev-team"),
      replicaSession("room-2-rust-team"),
    ]);

    const rendered = renderWithFakeTransport(
      () => <RoomGroupRail projects={[mixedProject()]} />,
      fake
    );
    try {
      await waitFor(() => expect(railButtonOrder()).toContain("all"));
      const tooltip = target<HTMLElement>("workgroupGroups.button.all").title;

      // F5: the short label follows the REAL directory prefix (decision D7).
      expect(tooltip).toContain("ROOM1:(dev-webpage-ui)");
      expect(tooltip).toContain("ROOM2:(dev-webpage-ui)");
      expect(tooltip).toContain("WG1:(dev-webpage-ui)");
      // Never the raw directory name, which is what an unrewired F5 renders.
      expect(tooltip).not.toContain("room-1-dev-team:(");

      // F4: the sort key is the slot number, so ROOM1 and WG1 (both slot 1)
      // precede ROOM2. An unrewired F4 returns MAX_SAFE_INTEGER for both Rooms
      // and sorts them after the legacy Workgroup instead.
      const room1 = tooltip.indexOf("ROOM1:(");
      const wg1 = tooltip.indexOf("WG1:(");
      const room2 = tooltip.indexOf("ROOM2:(");
      expect(room1).toBeGreaterThan(-1);
      expect(room2).toBeGreaterThan(Math.max(room1, wg1));
    } finally {
      rendered.cleanup();
    }
  });

  it("F4 gives a Room a real slot number, so it is not sorted last", () => {
    // `roomNumber` and `roomTooltipLabel` are module-private one-line wrappers;
    // their exact bodies are reproduced here so the semantics the rail depends
    // on are pinned even though the functions are not exported.
    const roomNumber = (name: string) => entityDirNumber(name) ?? Number.MAX_SAFE_INTEGER;
    const roomTooltipLabel = (name: string) => entityShortLabel(name) ?? name;

    expect(roomNumber("room-1-dev-team")).toBe(1);
    expect(roomNumber("wg-1-dev-team")).toBe(1);
    expect(roomNumber("room-12-dev-team")).toBe(12);
    expect(roomNumber("not-an-entity")).toBe(Number.MAX_SAFE_INTEGER);

    // Display-only, so deliberately case-INSENSITIVE, unlike F6's gate.
    expect(roomNumber("ROOM-3-team")).toBe(3);
    expect(roomTooltipLabel("room-1-dev-team")).toBe("ROOM1");
    expect(roomTooltipLabel("wg-1-dev-team")).toBe("WG1");
    expect(roomTooltipLabel("ROOM-1-dev-team")).toBe("ROOM1");
    expect(roomTooltipLabel("not-an-entity")).toBe("not-an-entity");
  });

  it("counts a CI-only room in the counter, the dot and the tooltip", async () => {
    const fake = new FakeTransport();
    fake.resolve("get_project_groups", groupsConfig({ groups: [] }));
    publishCi([[ciRepoPath("wg-1-dev-team"), "running"]]);

    const rendered = renderWithFakeTransport(
      () => <RoomGroupRail projects={[ciProject(["wg-1-dev-team"])]} />,
      fake
    );
    try {
      await waitFor(() => expect(railButtonOrder()).toContain("all"));
      // No session exists at all, so the counter can only move through the CI term.
      await waitFor(() =>
        expect(target("workgroupGroups.button.all").textContent).toContain("1/1")
      );
      await waitFor(() => expect(railDots()).toEqual(["all", "ungrouped"]));

      const tooltip = target<HTMLElement>("workgroupGroups.button.all").title;
      expect(tooltip).toContain("WG1:(CI)");
      expect(tooltip).not.toContain("No running agents");
    } finally {
      rendered.cleanup();
    }
  });

  it("shows the replica row and the CI row for a room that is both", async () => {
    const fake = new FakeTransport();
    fake.resolve("get_project_groups", groupsConfig({ groups: [] }));
    sessionsStore.setSessions([replicaSession("wg-1-dev-team")]);
    publishCi([[ciRepoPath("wg-1-dev-team"), "running"]]);

    const rendered = renderWithFakeTransport(
      () => <RoomGroupRail projects={[ciProject(["wg-1-dev-team"])]} />,
      fake
    );
    try {
      await waitFor(() => expect(railButtonOrder()).toContain("all"));
      await waitFor(() =>
        expect(target<HTMLElement>("workgroupGroups.button.all").title).toContain("WG1:(CI)")
      );
      const tooltip = target<HTMLElement>("workgroupGroups.button.all").title;
      expect(tooltip).toContain("WG1:(dev-webpage-ui)");
      // One room, counted once on both grounds.
      expect(target("workgroupGroups.button.all").textContent).toContain("1/1");
    } finally {
      rendered.cleanup();
    }
  });

  it("leaves the counter at 0/1 when the CI repo belongs to a non-coordinator", async () => {
    const fake = new FakeTransport();
    fake.resolve("get_project_groups", groupsConfig({ groups: [] }));
    publishCi([[ciRepoPath("wg-1-dev-team"), "running"]]);

    const rendered = renderWithFakeTransport(
      () => <RoomGroupRail projects={[ciProject(["wg-1-dev-team"], false)]} />,
      fake
    );
    try {
      await waitFor(() => expect(railButtonOrder()).toContain("all"));
      await waitFor(() =>
        expect(target("workgroupGroups.button.all").textContent).toContain("0/1")
      );
      expect(railDots()).toEqual([]);
      expect(target<HTMLElement>("workgroupGroups.button.all").title).toContain("No running agents");
    } finally {
      rendered.cleanup();
    }
  });

  it("sorts the tooltip by room number across both row kinds", async () => {
    const fake = new FakeTransport();
    fake.resolve("get_project_groups", groupsConfig({ groups: [] }));
    // wg2 works, wg1 only runs CI. Room number wins over row kind: an
    // append-CI-after-the-replicas rule would print wg2 first.
    sessionsStore.setSessions([replicaSession("wg-2-rust-team")]);
    publishCi([[ciRepoPath("wg-1-dev-team"), "running"]]);

    const rendered = renderWithFakeTransport(
      () => <RoomGroupRail projects={[ciProject(["wg-1-dev-team", "wg-2-rust-team"])]} />,
      fake
    );
    try {
      await waitFor(() => expect(railButtonOrder()).toContain("all"));
      await waitFor(() =>
        expect(target("workgroupGroups.button.all").textContent).toContain("2/2")
      );
      const body = target<HTMLElement>("workgroupGroups.button.all").title.split("\n").slice(1);
      expect(body).toEqual(["WG1:(CI)", "WG2:(dev-webpage-ui)"]);
    } finally {
      rendered.cleanup();
    }
  });
});
