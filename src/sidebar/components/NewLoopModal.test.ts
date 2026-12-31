// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createSignal } from "solid-js";
import { render } from "solid-js/web";
import type { AcWorkgroup } from "../../shared/types";
import { LoopAPI } from "../../shared/ipc";
import NewLoopModal from "./NewLoopModal";
import {
  accumulateCheckboxFromSessionStart,
  busyPolicyFromForceCheckbox,
  coordinatorOptionsFromWorkgroups,
  hasFiveCronFields,
  sessionStartFromAccumulateCheckbox,
} from "./loop-modal-helpers";

const m = vi.hoisted(() => ({
  create: vi.fn(),
  previewCron: vi.fn(),
  reloadProject: vi.fn(),
}));

vi.mock("../../shared/ipc", () => ({
  LoopAPI: {
    create: m.create,
    previewCron: m.previewCron,
  },
}));

vi.mock("../stores/project", () => ({
  projectStore: {
    reloadProject: m.reloadProject,
  },
}));

function workgroups(): AcWorkgroup[] {
  return [
    {
      name: "wg-10-dev-team",
      path: "C:\\Project\\.ac\\wg-10-dev-team",
      task: null,
      agents: [
        {
          name: "tech-lead",
          path: "C:\\Project\\.ac\\wg-10-dev-team\\__agent_tech-lead",
          repoPaths: [],
          isCoordinator: true,
        },
      ],
    },
  ];
}

async function settle(): Promise<void> {
  await Promise.resolve();
  await Promise.resolve();
}

function setInput(selector: string, value: string): void {
  const input = document.querySelector<HTMLInputElement | HTMLTextAreaElement>(selector);
  if (!input) throw new Error(`missing input ${selector}`);
  input.value = value;
  input.dispatchEvent(new Event("input", { bubbles: true }));
}

function setSelect(selector: string, value: string): void {
  const select = document.querySelector<HTMLSelectElement>(selector);
  if (!select) throw new Error(`missing select ${selector}`);
  select.value = value;
  select.dispatchEvent(new Event("change", { bubbles: true }));
}

function setCheckbox(selector: string, checked: boolean): void {
  const checkbox = document.querySelector<HTMLInputElement>(selector);
  if (!checkbox) throw new Error(`missing checkbox ${selector}`);
  checkbox.checked = checked;
  checkbox.dispatchEvent(new Event("change", { bubbles: true }));
}

async function makePreviewReady(): Promise<void> {
  await settle();
  vi.advanceTimersByTime(300);
  await settle();
}

const [first] = workgroups();
const second = { ...first, name: "room-2", path: "C:\\Project\\.ac\\room-2" };
const initial = {
  roomPath: first.path, workgroup: first.name, coordinatorName: first.agents[0].name,
};
const unavailable = "Orchestrator unavailable. Select another room.";
const daily = "0 9 * * *";
const stamp = "2026-06-14T12:00:00Z";

function mount(target?: typeof initial, data = workgroups()) {
  const [rooms, setRooms] = createSignal(data);
  const root = document.createElement("div");
  document.body.append(root);
  const onClose = vi.fn();
  const unmount = render(
    () =>
      NewLoopModal({
        projectPath: "C:\\Project",
        initial: target,
        get workgroups() { return rooms(); },
        onClose,
      }),
    root,
  );
  return {
    setRooms, onClose,
    dispose() {
      unmount();
      root.remove();
    },
  };
}

function button(label: string) {
  const found = Array.from(document.querySelectorAll("button"))
    .find((b) => b.textContent?.trim() === label);
  if (!found) throw new Error(`Missing button ${label}`);
  return found;
}

const createButton = () =>
  document.querySelector<HTMLButtonElement>('[data-ac-testid="loop.new.create"]')!;
const roomSelect = () => document.querySelector<HTMLSelectElement>("#new-loop-workgroup")!;
const cron = () => document.querySelector<HTMLInputElement>("#new-loop-cron")!;
const output = () => document.querySelector("output")?.textContent;
const dates = () => Array.from(document.querySelectorAll("ol li"), (li) => li.textContent);
const formatted = (value: string) => new Intl.DateTimeFormat(undefined, {
  dateStyle: "medium", timeStyle: "short",
}).format(new Date(value));

function key(el: Element, key: string, options: KeyboardEventInit = {}) {
  el.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, ...options }));
}

function fill(expr = daily) {
  setInput("#new-loop-name", "  Standup  ");
  setInput("#new-loop-prompt", " Keep spacing ");
  setInput("#new-loop-cron", expr);
}

function expectPayload(workgroup: string, expr = daily) {
  expect(m.create).toHaveBeenCalledExactlyOnceWith("C:\\Project", {
    name: "Standup",
    workgroup,
    expr,
    promptBody: " Keep spacing ",
    enabled: true,
    busyCoordinator: "waitUntilIdle",
    sessionStart: "fresh",
  });
}

function pendingPreview() {
  let resolve!: (value: { upcoming: string[] }) => void;
  let reject!: (reason: Error) => void;
  const promise = new Promise<{ upcoming: string[] }>((yes, no) => {
    resolve = yes;
    reject = no;
  });
  m.previewCron.mockReturnValueOnce(promise);
  return { resolve, reject };
}

function choose(label: string, value: string) {
  const control = Array.from(document.querySelectorAll("label"))
    .find((el) => el.querySelector("span")?.textContent === label)?.control;
  if (!(control instanceof HTMLSelectElement)) throw new Error(`Missing select ${label}`);
  control.value = value;
  control.dispatchEvent(new Event("change", { bubbles: true }));
}

/**
 * Fills the new-loop form, submits it and asserts the `LoopAPI.create` payload.
 *
 * Data only: the checkbox list is iterated, never branched on, and every
 * differing value stays literal at the call site. See
 * `docs/testing/test-code-duplication.md`.
 */
async function expectCreateCalledWith({
  checkboxes,
  expected,
}: {
  checkboxes: ReadonlyArray<{ selector: string; checked: boolean }>;
  expected: Record<string, unknown>;
}): Promise<void> {
  const { dispose } = mount();

  setInput('[data-ac-testid="loop.new.name"]', "Weekday standup");
  setInput('[data-ac-testid="loop.new.cron"]', "0 9 * * 1-5");
  setSelect('[data-ac-testid="loop.new.workgroup"]', "wg-10-dev-team");
  setInput('[data-ac-testid="loop.new.prompt"]', "Summarize blockers");
  for (const { selector, checked } of checkboxes) setCheckbox(selector, checked);
  await makePreviewReady();

  document.querySelector<HTMLButtonElement>('[data-ac-testid="loop.new.create"]')?.click();
  await settle();

  expect(LoopAPI.create).toHaveBeenCalledWith("C:\\Project", expect.objectContaining(expected));

  dispose();
}

describe("Loop modal helpers", () => {
  it("validates five-field cron expressions and coordinator options", () => {
    expect(hasFiveCronFields("0 9 * * 1-5")).toBe(true);
    expect(hasFiveCronFields("0 0 9 * * 1-5")).toBe(false);
    expect(coordinatorOptionsFromWorkgroups(workgroups())).toEqual([
      {
        workgroup: "wg-10-dev-team",
        coordinatorName: "tech-lead",
        label: "wg-10-dev-team - tech-lead",
      },
    ]);
  });

  it("maps the force checkbox to the backend busy policy values", () => {
    expect(busyPolicyFromForceCheckbox(false)).toBe("waitUntilIdle");
    expect(busyPolicyFromForceCheckbox(true)).toBe("forceInject");
  });

  it("round-trips the accumulate checkbox and the session-start values", () => {
    expect(sessionStartFromAccumulateCheckbox(false)).toBe("fresh");
    expect(sessionStartFromAccumulateCheckbox(true)).toBe("accumulate");
    expect(accumulateCheckboxFromSessionStart("fresh")).toBe(false);
    expect(accumulateCheckboxFromSessionStart("accumulate")).toBe(true);
  });
});

describe("NewLoopModal", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.clearAllMocks();
    m.previewCron.mockResolvedValue({
      nextDueAt: "2026-06-14T12:00:00Z",
      upcoming: ["2026-06-14T12:00:00Z"],
    });
    m.create.mockResolvedValue({ summary: null, promptBody: "" });
    m.reloadProject.mockResolvedValue(undefined);
  });

  afterEach(() => {
    document.body.innerHTML = "";
    vi.useRealTimers();
  });

  it.each([false, true])("creates once with the current shortcut target (change %s)", async (
    change,
  ) => {
    const { dispose, onClose } = mount(initial, [first, second]);
    fill();
    await makePreviewReady();
    expect(roomSelect()).toBeNull();
    expect(document.body.textContent).toContain("wg-10-dev-team - tech-lead");
    if (change) {
      button("Change room").click();
      expect(document.activeElement).toBe(roomSelect());
      expect(roomSelect().value).toBe(first.name);
      setSelect("#new-loop-workgroup", second.name);
    }
    key(cron(), "Enter", { ctrlKey: true, isComposing: true });
    expect(m.create).not.toHaveBeenCalled();
    key(cron(), "Enter", { metaKey: true });
    key(cron(), "Enter", { ctrlKey: true });
    createButton().click();
    await settle();
    expectPayload(change ? second.name : first.name);
    expect(m.reloadProject).toHaveBeenCalledWith("C:\\Project");
    expect(onClose).toHaveBeenCalledTimes(1);
    dispose();
  });

  const replacements = [
    { label: "empty", rooms: [] },
    { label: "removed", rooms: [second] },
    { label: "path", rooms: [{ ...first, path: second.path }] },
    { label: "duplicate", rooms: [first, { ...first, path: second.path, agents: [] }] },
    { label: "orchestrator", rooms: [{
      ...first, agents: [{ ...first.agents[0], name: "replacement" }, ...first.agents],
    }] },
  ];
  it.each(replacements)("requires explicit recovery for $label before and after mount", async (
    { rooms },
  ) => {
    for (const staleAtOpen of [true, false]) {
      const { dispose, setRooms } = mount(initial, staleAtOpen ? rooms : [first]);
      fill();
      await makePreviewReady();
      if (!staleAtOpen) setRooms(rooms);
      expect(roomSelect().disabled).toBe(!rooms.length);
      expect(roomSelect().value).toBe("");
      expect(document.body.textContent).toContain(unavailable);
      setRooms([first]);
      expect(roomSelect().value).toBe("");
      expect(createButton().disabled).toBe(true);
      key(cron(), "Enter", { ctrlKey: true });
      key(cron(), "Enter", { metaKey: true });
      expect(m.create).not.toHaveBeenCalled();
      setSelect("#new-loop-workgroup", first.name);
      expect(document.body.textContent).not.toContain(unavailable);
      expect(createButton().disabled).toBe(false);
      setRooms([second]);
      expect(createButton().disabled).toBe(true);
      expect(roomSelect().value).toBe("");
      setSelect("#new-loop-workgroup", second.name);
      expect(createButton().disabled).toBe(false);
      dispose();
    }
  });

  it("revalidates a changed target and preserves fields on create failure", async () => {
    const { dispose, setRooms, onClose } = mount(initial, [first, second]);
    button("Change room").click();
    setSelect("#new-loop-workgroup", second.name);
    fill();
    await makePreviewReady();
    setRooms([{ ...second, path: first.path }]);
    expect(roomSelect().value).toBe("");
    expect(createButton().disabled).toBe(true);
    setSelect("#new-loop-workgroup", second.name);
    const log = vi.spyOn(console, "error").mockImplementation(() => {});
    m.create.mockRejectedValueOnce(new Error("Loop exists"));
    createButton().click();
    await settle();
    log.mockRestore();
    expectPayload(second.name);
    expect(onClose).not.toHaveBeenCalled();
    expect(document.body.textContent).toContain("Loop exists");
    expect(cron().value).toBe(daily);
    expect(roomSelect().value).toBe(second.name);
    expect(createButton().disabled).toBe(false);
    key(cron(), "Escape");
    expect(onClose).toHaveBeenCalledOnce();
    dispose();
    const reopened = mount(undefined, [first, second]);
    expect(cron().value).toBe("");
    expect(roomSelect().value).toBe("");
    expect(document.body.textContent).not.toContain("Loop exists");
    reopened.dispose();
  });

  it("guards regular selection against a removed room", async () => {
    const { setRooms, dispose } = mount();
    fill();
    await makePreviewReady();
    expect(createButton().disabled).toBe(false);
    setRooms([second]);
    key(cron(), "Enter", { ctrlKey: true });
    expect(createButton().disabled).toBe(true);
    expect(m.create).not.toHaveBeenCalled();
    dispose();
  });

  it("previews and submits exactly the chosen Weekly schedule and room", async () => {
    const { dispose } = mount(undefined, [first, second]);
    const pending = pendingPreview();
    fill("");
    setSelect("#new-loop-workgroup", second.name);
    button("Frequency").click();
    expect(output()).toBe("");
    choose("Frequency", "Weekly");
    for (const day of ["Tue", "Thu", "Fri"]) button(day).click();
    const expr = "0 9 * * 1,3";
    expect(output()).toBe(expr);
    expect(createButton().disabled).toBe(true);
    vi.advanceTimersByTime(299);
    expect(m.previewCron).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(m.previewCron).toHaveBeenCalledExactlyOnceWith(expr);
    expect(createButton().disabled).toBe(true);
    pending.resolve({ upcoming: [stamp] });
    await settle();
    expect(document.body.textContent).toContain("Lunes y miércoles a las 09:00");
    expect(dates()).toEqual([formatted(stamp)]);
    expect(createButton().disabled).toBe(false);
    createButton().click();
    await settle();
    expectPayload(second.name, expr);
    dispose();
  });

  it.each([" 0  9 * * MON ", "7 */2 * * *"])("preserves %s across tab navigation", (expr) => {
    const { dispose } = mount();
    setInput("#new-loop-cron", expr);
    const custom = button("Custom cron");
    const frequency = button("Frequency");
    const presets = button("Presets");
    expect(custom.tabIndex).toBe(0);
    expect(custom.getAttribute("aria-selected")).toBe("true");
    for (const tab of [presets, frequency, custom]) {
      const panel = document.getElementById(tab.getAttribute("aria-controls")!)!;
      expect(panel.getAttribute("aria-labelledby")).toBe(tab.id);
      expect(panel.getAttribute("role")).toBe("tabpanel");
    }
    key(custom, "ArrowRight");
    expect(document.activeElement).toBe(presets);
    expect(output()).toBe(expr);
    key(presets, "ArrowLeft");
    expect(document.activeElement).toBe(custom);
    key(custom, "Home");
    key(presets, "ArrowRight");
    expect(document.activeElement).toBe(frequency);
    expect(frequency.tabIndex).toBe(0);
    expect(custom.tabIndex).toBe(-1);
    expect(document.body.textContent).toContain("Custom cron preserved");
    choose("Frequency", "Daily");
    expect(output()).toBe(expr);
    key(frequency, "End");
    expect(document.activeElement).toBe(custom);
    expect(cron().value).toBe(expr);
    frequency.click();
    button("Use frequency").click();
    expect(output()).toBe(daily);
    custom.click();
    expect(cron().value).toBe(daily);
    setInput("#new-loop-cron", expr);
    presets.click();
    button("Weekdays at 09:00").click();
    expect(button("Weekdays at 09:00").getAttribute("aria-pressed")).toBe("true");
    expect(button("Daily at 09:00").getAttribute("aria-pressed")).toBe("false");
    expect(output()).toBe("0 9 * * 1-5");
    dispose();
  });

  it("applies defaults explicitly and retains incomplete time and the last weekday", async () => {
    const { dispose } = mount();
    fill("");
    button("Frequency").click();
    button("Use frequency").click();
    expect(output()).toBe("*/15 * * * *");
    choose("Unit", "hours");
    expect(output()).toBe("0 */2 * * *");
    choose("Minute", "5");
    choose("Interval", "4");
    expect(output()).toBe("5 */4 * * *");
    choose("Unit", "minutes");
    expect(output()).toBe("*/15 * * * *");
    button("Custom cron").click();
    setInput("#new-loop-cron", " 05  07 * * 1,3 ");
    button("Frequency").click();
    expect(output()).toBe(" 05  07 * * 1,3 ");
    button("Mon").click();
    button("Wed").click();
    expect(button("Wed").getAttribute("aria-pressed")).toBe("true");
    expect(output()).toBe("5 7 * * 3");
    await makePreviewReady();
    expect(createButton().disabled).toBe(false);
    setInput('[type="time"]', "");
    expect(output()).toBe("");
    expect(createButton().disabled).toBe(true);
    expect(dates()).toEqual([]);
    setInput('[type="time"]', "23:59");
    expect(output()).toBe("59 23 * * 3");
    choose("Frequency", "Monthly");
    expect(output()).toBe("59 23 1 * *");
    choose("Day", "31");
    expect(output()).toBe("59 23 31 * *");
    dispose();
  });

  it.each([0, 1, 5])("shows %i upcoming runs in server order and browser time", async (n) => {
    const { dispose } = mount();
    const upcoming = Array.from({ length: n }, (_, i) => `2026-06-1${i}T12:00:00Z`);
    m.previewCron.mockResolvedValueOnce({ nextDueAt: stamp, upcoming });
    fill();
    await makePreviewReady();
    expect(dates()).toEqual(upcoming.map(formatted));
    const text = document.body.textContent;
    expect(text).toContain(n ? `Next run: ${formatted(upcoming[0])}` : "No upcoming run found");
    expect(text).toContain("Todos los días a las 09:00");
    expect(text).toContain("Próximas ejecuciones");
    expect(text).toContain(Intl.DateTimeFormat().resolvedOptions().timeZone);
    expect(createButton().disabled).toBe(false);
    setInput("#new-loop-cron", "0 9 * * MON");
    expect(dates()).toEqual([]);
    expect(document.body.textContent).not.toContain("Todos los días");
    expect(createButton().disabled).toBe(true);
    await makePreviewReady();
    expect(dates()).toEqual([formatted(stamp)]);
    expect(document.body.textContent).not.toContain("a las 09:00");
    expect(createButton().disabled).toBe(false);
    dispose();
  });

  it("rejects incomplete cron locally and clears rejected or cancelled previews", async () => {
    const { dispose } = mount();
    fill();
    for (const value of ["* * * *", "0 0 9 * * *", ""]) {
      setInput("#new-loop-cron", value);
      await makePreviewReady();
      expect(createButton().disabled).toBe(true);
      expect(m.previewCron).not.toHaveBeenCalled();
      expect(document.body.textContent?.includes("must have exactly five fields")).toBe(!!value);
    }
    m.previewCron.mockRejectedValueOnce(new Error("Cron rejected"));
    setInput("#new-loop-cron", daily);
    await makePreviewReady();
    expect(document.body.textContent).toContain("Cron rejected");
    expect(createButton().disabled).toBe(true);
    setInput("#new-loop-cron", "0 10 * * *");
    dispose();
    await makePreviewReady();
    expect(m.previewCron).toHaveBeenCalledOnce();
  });

  it.each([
    { staleFirst: true, reject: false },
    { staleFirst: true, reject: true },
    { staleFirst: false, reject: false },
    { staleFirst: false, reject: true },
  ])("ignores A1 and B during A/B/A ($staleFirst, $reject)", async ({ staleFirst, reject }) => {
    const { dispose } = mount();
    const a1 = pendingPreview();
    const b = pendingPreview();
    const a2 = pendingPreview();
    fill();
    await makePreviewReady();
    setInput("#new-loop-cron", "0 10 * * *");
    await makePreviewReady();
    setInput("#new-loop-cron", daily);
    await makePreviewReady();
    expect(m.previewCron.mock.calls).toEqual([[daily], ["0 10 * * *"], [daily]]);
    const check = async (ready: boolean) => {
      await settle();
      expect(dates()).toEqual(ready ? [formatted(stamp)] : []);
      expect(document.body.textContent).not.toContain("Old error");
      expect(createButton().disabled).toBe(!ready);
    };
    if (!staleFirst) {
      a2.resolve({ upcoming: [stamp] });
      await check(true);
    }
    if (reject) a1.reject(new Error("Old error"));
    else a1.resolve({ upcoming: ["2025-05-05T10:00:00Z"] });
    await check(!staleFirst);
    b.resolve({ upcoming: ["2024-02-02T12:00:00Z"] });
    await check(!staleFirst);
    if (staleFirst) {
      a2.resolve({ upcoming: [stamp] });
      await check(true);
    }
    dispose();
  });

  it("ignores a pending response after unmount", async () => {
    const { dispose } = mount();
    const pending = pendingPreview();
    fill();
    await makePreviewReady();
    dispose();
    const next = mount();
    pending.resolve({ upcoming: [stamp] });
    await settle();
    expect(dates()).toEqual([]);
    expect(createButton().disabled).toBe(true);
    next.dispose();
  });

  it("disables creation when no workgroup has a coordinator", () => {
    const root = document.createElement("div");
    document.body.append(root);
    const dispose = render(
      () =>
        NewLoopModal({
          projectPath: "C:\\Project",
          workgroups: [
            {
              name: "wg-10-dev-team",
              path: "C:\\Project\\.ac\\wg-10-dev-team",
              task: null,
              agents: [],
            },
          ],
          onClose: () => {},
        }),
      root,
    );

    expect(createButton().disabled).toBe(true);
    expect(document.body.textContent).toContain("verified orchestrator");

    dispose();
  });

  it("always renders the exact schedule-start notice", () => {
    const root = document.createElement("div");
    document.body.append(root);
    const dispose = render(
      () =>
        NewLoopModal({
          projectPath: "C:\\Project",
          workgroups: workgroups(),
          onClose: () => {},
        }),
      root,
    );

    expect(
      document
        .querySelector<HTMLElement>('[data-ac-testid="loop.new.scheduleStart"]')
        ?.textContent?.trim(),
    ).toBe(
      "The schedule starts when you create this Loop. The first run is counted from that moment.",
    );

    dispose();
  });

  it("creates with waitUntilIdle when force inject is unchecked", async () => {
    await expectCreateCalledWith({
      checkboxes: [],
      expected: {
        name: "Weekday standup",
        expr: "0 9 * * 1-5",
        workgroup: "wg-10-dev-team",
        promptBody: "Summarize blockers",
        busyCoordinator: "waitUntilIdle",
      },
    });
  });

  it("creates with forceInject when the force checkbox is checked", async () => {
    await expectCreateCalledWith({
      checkboxes: [{ selector: '[data-ac-testid="loop.new.forceInject"]', checked: true }],
      expected: { busyCoordinator: "forceInject" },
    });
  });

  it("creates with sessionStart fresh when the accumulate checkbox is untouched", async () => {
    await expectCreateCalledWith({
      checkboxes: [],
      expected: { sessionStart: "fresh" },
    });
  });

  it("creates with sessionStart accumulate when the accumulate checkbox is checked", async () => {
    await expectCreateCalledWith({
      checkboxes: [{ selector: '[data-ac-testid="loop.new.accumulate"]', checked: true }],
      expected: { sessionStart: "accumulate", busyCoordinator: "waitUntilIdle" },
    });
  });
});

describe("NewLoopModal checkbox labels", () => {
  it("keeps checkbox label text unchanged", () => {
    const root = document.createElement("div");
    document.body.append(root);
    const dispose = render(
      () =>
        NewLoopModal({
          projectPath: "C:\\Project",
          workgroups: workgroups(),
          onClose: () => {},
        }),
      root,
    );

    const checkboxText = Array.from(
      document.querySelectorAll("label.loop-checkbox-field"),
      (label) => label.textContent,
    );
    expect(checkboxText).toEqual([
      "Enabled",
      "Force inject even if orchestrator is busy",
      "Continue the previous conversation each run",
    ]);

    dispose();
    root.remove();
  });
});
