// @vitest-environment jsdom
import { createComponent } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  click, installBrowserDomStubs, renderWithFakeTransport, resetUiStoresForTests, waitFor,
} from "../../shared/testing/ui-harness";
import RoomGroupRail from "../components/RoomGroupRail";
import {
  createIndicatorGroupsConfig, createRailProject, createRailRoom, defaultIndicatorRooms,
  railButtonOf,
} from "../components/room-group-rail-fixtures";
import { sidebarViewStore } from "./sidebar-view";
import { workgroupGroupsStore } from "./workgroup-groups";

describe("sidebarViewStore", () => {
  let restoreDom: () => void;

  beforeEach(() => {
    restoreDom = installBrowserDomStubs();
    resetUiStoresForTests();
    sidebarViewStore.resetForTests();
  });
  afterEach(() => {
    sidebarViewStore.resetForTests();
    resetUiStoresForTests();
    restoreDom();
  });

  it("starts on Rooms with the oldest update first, also after a restart", async () => {
    const startsAtDefaults = async () => {
      vi.resetModules();
      const { sidebarViewStore: fresh } = await import("./sidebar-view");
      expect(fresh.view()).toBe("rooms");
      expect(fresh.newestFirst()).toBe(false);
      return fresh;
    };
    const store = await startsAtDefaults();
    store.show("updates");
    store.toggleOrder();
    expect(store.view()).toBe("updates");
    expect(store.newestFirst()).toBe(true);
    store.toggleOrder();
    expect(store.newestFirst()).toBe(false);
    store.toggleOrder();
    await startsAtDefaults();
  });

  it("goes back to Rooms when a rail group is pressed, even the selected one", async () => {
    const project = createRailProject(defaultIndicatorRooms(createRailRoom));
    const fake = new FakeTransport();
    fake.resolve("get_project_groups", createIndicatorGroupsConfig());
    const rail = () => createComponent(RoomGroupRail, { projects: [project] });
    const rendered = renderWithFakeTransport(rail, fake);
    try {
      await waitFor(() => { railButtonOf("Project", "ui"); });
      for (let press = 0; press < 2; press += 1) {
        sidebarViewStore.show("updates");
        click(railButtonOf("Project", "ui"));
        expect(sidebarViewStore.view()).toBe("rooms");
        expect(workgroupGroupsStore.selection(project.path)).toEqual({ kind: "group", id: "ui" });
      }
    } finally {
      rendered.cleanup();
    }
  });
});
