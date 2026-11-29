// @vitest-environment jsdom
// Window listeners of the category and room-header menus (openPortalMenu).
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import TemporaryRoomsPanel from "./TemporaryRoomsPanel";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  baseSettings,
  click,
  contextMenu,
  installBrowserDomStubs,
  renderWithFakeTransport,
  resetUiStoresForTests,
} from "../../shared/testing/ui-harness";
import { tempRoomsStore } from "../stores/temp-rooms";
import { defaultGroupsConfig } from "../stores/workgroup-groups";

const ROOM = {
  name: "temp-room-tr01",
  path: "/cfg/temp-room-tr01",
  unleashed: false,
  taskTitle: null,
};
const CATEGORY = {
  name: "category",
  opener: "tempRooms.header",
  menu: "tempRooms.menu",
  action: "tempRooms.menu.create",
};
const HEADER = {
  name: "room header",
  opener: `tempRoom.${ROOM.name}.header`,
  menu: "tempRoom.headerMenu",
  action: "tempRoom.headerMenu.delete",
};
type Menu = typeof CATEGORY;

type Registration = { type: string; listener: EventListener; capture: boolean };
const MENU_EVENTS = ["click", "contextmenu", "keydown"];

const byId = (id: string) => document.querySelector<HTMLElement>(`[data-ac-testid="${id}"]`);
const escape = () =>
  document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));

describe("TemporaryRoomsPanel menu window listeners", () => {
  // Every live window registration of the three types, in registration order.
  let live: Registration[] = [];
  // What was live just before the first menu opened: never this menu's.
  let before: Registration[] = [];
  let restoreDom: () => void = () => {};
  let unmount: () => void = () => {};

  beforeEach(async () => {
    live = [];
    const add = window.addEventListener.bind(window);
    const remove = window.removeEventListener.bind(window);
    const find = (type: string, listener: unknown, capture: boolean) =>
      live.find((r) => r.type === type && r.listener === listener && r.capture === capture);
    const captureOf = (options: unknown) =>
      typeof options === "object" && options !== null
        ? !!(options as AddEventListenerOptions).capture
        : !!options;
    vi.spyOn(window, "addEventListener").mockImplementation(
      (type: string, listener: unknown, options?: boolean | AddEventListenerOptions) => {
        const capture = captureOf(options);
        if (MENU_EVENTS.includes(type) && !find(type, listener, capture)) {
          live.push({ type, listener: listener as EventListener, capture });
        }
        add(type, listener as EventListener, options);
      },
    );
    vi.spyOn(window, "removeEventListener").mockImplementation(
      (type: string, listener: unknown, options?: boolean | EventListenerOptions) => {
        const gone = find(type, listener, captureOf(options));
        live = live.filter((r) => r !== gone);
        remove(type, listener as EventListener, options);
      },
    );

    restoreDom = installBrowserDomStubs();
    tempRoomsStore.resetForTests();
    resetUiStoresForTests();
    const fake = new FakeTransport();
    fake.resolve("get_settings", baseSettings());
    fake.resolve("list_temp_rooms", [ROOM]);
    fake.resolve("get_temp_room_groups", defaultGroupsConfig());
    // Create stays pending: only its synchronous closeMenus() matters here.
    fake.onInvoke("create_temp_room", () => new Promise(() => {}));
    const rendered = renderWithFakeTransport(() => <TemporaryRoomsPanel />, fake);
    let mounted = true;
    unmount = () => {
      if (mounted) rendered.cleanup();
      mounted = false;
    };
    // The fake transport answers in microtasks, so no real timer is needed.
    for (let turn = 0; turn < 100 && !byId(HEADER.opener); turn++) await Promise.resolve();
    expect(byId(HEADER.opener)).not.toBeNull();

    // Faked only now, so the first menu's timer is the only one pending.
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    before = [...live];
  });

  afterEach(() => {
    try {
      unmount();
    } finally {
      vi.clearAllTimers();
      vi.useRealTimers();
      vi.restoreAllMocks();
      // A leaked listener must not reach the next test.
      for (const r of live) {
        if (!before.includes(r)) window.removeEventListener(r.type, r.listener, r.capture);
      }
      restoreDom();
      tempRoomsStore.resetForTests();
      resetUiStoresForTests();
      document.body.replaceChildren();
    }
  });

  const menuListeners = () => live.filter((r) => !before.includes(r));
  const leftover = () => menuListeners().map((r) => `${r.type} capture=${r.capture}`);

  function openPending(menu: Menu) {
    contextMenu(byId(menu.opener)!);
    expect(byId(menu.menu)).not.toBeNull();
    expect(menuListeners()).toEqual([]);
    expect(vi.getTimerCount()).toBe(1);
  }

  function openSettled(menu: Menu) {
    openPending(menu);
    vi.runAllTimers();
    // This is how the menu's listeners are told apart: one function, three types.
    expect(leftover()).toEqual(MENU_EVENTS.map((type) => `${type} capture=false`));
    expect(new Set(menuListeners().map((r) => r.listener)).size).toBe(1);
  }

  describe.each([
    { menu: CATEGORY, other: HEADER },
    { menu: HEADER, other: CATEGORY },
  ])("$menu.name menu", ({ menu, other }) => {
    it("leaves no listener when its action closes it before the timer runs", () => {
      openPending(menu);
      click(byId(menu.action)!);
      expect(byId(menu.menu)).toBeNull();
      vi.runAllTimers();
      expect(leftover()).toEqual([]);
    });

    it("leaves no listener when another menu replaces it before the timer runs", () => {
      openPending(menu);
      contextMenu(byId(other.opener)!);
      expect(byId(menu.menu)).toBeNull();
      expect(byId(other.menu)).not.toBeNull();
      vi.runAllTimers();
      escape();
      expect(byId(other.menu)).toBeNull();
      expect(leftover()).toEqual([]);
    });

    it("leaves no listener when the panel unmounts before the timer runs", () => {
      openPending(menu);
      unmount();
      expect(byId(menu.menu)).toBeNull();
      vi.runAllTimers();
      expect(leftover()).toEqual([]);
    });

    it.each([
      { how: "Escape", close: escape },
      { how: "an outside click", close: () => click(document.body) },
      { how: "an outside right-click", close: () => contextMenu(document.body) },
    ])("control: $how closes it once the timer has run", ({ close }) => {
      openSettled(menu);
      close();
      expect(byId(menu.menu)).toBeNull();
      expect(leftover()).toEqual([]);
    });

    it("control: a click inside does not close it", () => {
      openSettled(menu);
      click(byId(menu.menu)!);
      expect(byId(menu.menu)).not.toBeNull();
      expect(leftover()).toHaveLength(3);
      escape();
      expect(byId(menu.menu)).toBeNull();
      expect(leftover()).toEqual([]);
    });
  });
});
