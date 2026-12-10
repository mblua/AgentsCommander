// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { executeAutomationRequest, resetAutomationBridgeForTests } from "./automation-bridge";
import type { UiAutomationAction } from "./types";
import {
  addTarget,
  domRect,
  listenerCleanups,
  makeVisible,
  request,
} from "./automation-bridge.testkit";

const terminalAutomation = vi.hoisted(() => ({
  execute: vi.fn(),
  reset: vi.fn(),
}));

vi.mock("./ipc", () => ({
  AutomationAPI: {
    complete: vi.fn(() => Promise.resolve()),
    enabled: vi.fn(() => Promise.resolve(false)),
    frontendReady: vi.fn(() => Promise.resolve()),
    executeTerminalController: terminalAutomation.execute,
    resetTerminalControllerForTests: terminalAutomation.reset,
  },
  onUiAutomationRequest: vi.fn(() => Promise.resolve(() => {})),
}));

let topmostElement: Element | null = null;

describe("automation bridge", () => {
  beforeEach(() => {
    topmostElement = null;
    // LOAD-BEARING, not hygiene. The sticky pointer is module scope and
    // `document.body.innerHTML = ""` below detaches the hovered node without
    // clearing it, so without this the next test's first hover sees a detached
    // `from` and takes the staleFrom branch: A13 would fail on test ORDER alone.
    // beforeEach (not afterEach) because it is self-defending.
    resetAutomationBridgeForTests();
    terminalAutomation.execute.mockReset().mockReturnValue(null);
    terminalAutomation.reset.mockClear();
    Object.defineProperty(document, "elementFromPoint", {
      configurable: true,
      value: vi.fn(() => topmostElement),
    });
  });

  afterEach(() => {
    while (listenerCleanups.length > 0) listenerCleanups.pop()!();
    document.body.innerHTML = "";
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("queries a visible button target", async () => {
    const button = addTarget("button", "onboarding.confirm", "Set up Coding Agent");
    button.setAttribute("data-ac-role", "button");
    button.setAttribute("data-ac-state", "ready");

    const response = await executeAutomationRequest("main", request("query", "onboarding.confirm"));

    expect(response.ok).toBe(true);
    if (!response.ok) throw new Error(response.message);
    expect(response.target).toMatchObject({
      testId: "onboarding.confirm",
      role: "button",
      state: "ready",
      text: "Set up Coding Agent",
      visible: true,
      disabled: false,
    });
  });

  it("reports a null state when data-ac-state is missing", async () => {
    addTarget("button", "onboarding.noState", "No state");

    const response = await executeAutomationRequest("main", request("query", "onboarding.noState"));

    expect(response.ok).toBe(true);
    if (!response.ok) throw new Error(response.message);
    expect(response.target.state).toBeNull();
  });

  it("clicks a visible enabled target", async () => {
    const button = addTarget("button", "onboarding.agentPreset.codex", "Codex");
    topmostElement = button;
    const onClick = vi.fn();
    button.addEventListener("click", onClick);

    const response = await executeAutomationRequest(
      "main",
      request("click", "onboarding.agentPreset.codex"),
    );

    expect(response.ok).toBe(true);
    expect(onClick).toHaveBeenCalledTimes(1);
  });

  it("dispatches contextmenu on a visible enabled target", async () => {
    const rect = domRect(40, 60, 200, 80);
    const header = addTarget("div", "project.loops.header.test", "Loops");
    makeVisible(header, rect);
    topmostElement = header;
    const onContextMenu = vi.fn((event: MouseEvent) => {
      event.preventDefault();
      addTarget("button", "loop.action.new.test", "New loop");
    });
    header.addEventListener("contextmenu", onContextMenu);

    const response = await executeAutomationRequest(
      "main",
      request("contextClick", "project.loops.header.test"),
    );
    const menuResponse = await executeAutomationRequest(
      "main",
      request("query", "loop.action.new.test"),
    );

    if (!response.ok) throw new Error(response.message);
    expect(response.ok).toBe(true);
    expect(onContextMenu).toHaveBeenCalledTimes(1);
    const event = onContextMenu.mock.calls[0]?.[0];
    if (!event) throw new Error("expected contextmenu event");
    expect(event).toBeInstanceOf(MouseEvent);
    expect(event.button).toBe(2);
    expect(event.buttons).toBe(2);
    expect(event.clientX).toBe(140);
    expect(event.clientY).toBe(100);
    expect(event.defaultPrevented).toBe(true);
    expect(menuResponse.ok).toBe(true);
  });

  it("dispatches contextmenu on a disabled loop row domain state", async () => {
    const row = addTarget("div", "loop.row.test.weekday-standup", "Weekday standup");
    row.setAttribute("data-ac-state", "loop-disabled");
    topmostElement = row;
    const onContextMenu = vi.fn((event: MouseEvent) => {
      event.preventDefault();
      addTarget("button", "loop.action.toggle.test.weekday-standup", "Enable");
    });
    row.addEventListener("contextmenu", onContextMenu);

    const response = await executeAutomationRequest(
      "main",
      request("contextClick", "loop.row.test.weekday-standup"),
    );
    const menuResponse = await executeAutomationRequest(
      "main",
      request("query", "loop.action.toggle.test.weekday-standup"),
    );

    if (!response.ok) throw new Error(response.message);
    expect(response.ok).toBe(true);
    expect(onContextMenu).toHaveBeenCalledTimes(1);
    expect(menuResponse.ok).toBe(true);
  });

  it("waits for click-driven dynamic targets before completing", async () => {
    const button = addTarget("button", "settings.agent.addCustom", "+ Custom Agent");
    topmostElement = button;
    button.addEventListener("click", () => {
      void Promise.resolve().then(() => {
        addTarget("div", "settings.agentRow.1", "New Agent");
        addTarget("input", "settings.agentRow.1.label");
        addTarget("button", "settings.agentRow.1.remove", "Remove agent");
      });
    });

    const clickResponse = await executeAutomationRequest(
      "main",
      request("click", "settings.agent.addCustom"),
    );
    const rowResponse = await executeAutomationRequest(
      "main",
      request("query", "settings.agentRow.1"),
    );
    const labelResponse = await executeAutomationRequest(
      "main",
      request("query", "settings.agentRow.1.label"),
    );
    const removeResponse = await executeAutomationRequest(
      "main",
      request("query", "settings.agentRow.1.remove"),
    );

    expect(clickResponse.ok).toBe(true);
    expect(rowResponse.ok).toBe(true);
    expect(labelResponse.ok).toBe(true);
    expect(removeResponse.ok).toBe(true);
  });

  it("queries settings row parents and disabled preset targets", async () => {
    const row = addTarget("div", "settings.agentRow.0");
    row.setAttribute("data-ac-role", "group");
    const preset = addTarget("button", "settings.agentPreset.codex", "+ Codex");
    preset.setAttribute("data-ac-role", "button");
    preset.setAttribute("data-ac-state", "disabled");
    preset.disabled = true;

    const rowResponse = await executeAutomationRequest(
      "main",
      request("query", "settings.agentRow.0"),
    );
    const presetResponse = await executeAutomationRequest(
      "main",
      request("query", "settings.agentPreset.codex"),
    );

    expect(rowResponse.ok).toBe(true);
    expect(presetResponse.ok).toBe(true);
    if (!presetResponse.ok) throw new Error(presetResponse.message);
    expect(presetResponse.target).toMatchObject({
      testId: "settings.agentPreset.codex",
      disabled: true,
      state: "disabled",
    });
  });

  it("returns allow-listed data-ac metadata without value-like attributes", async () => {
    const source = addTarget("span", "settings.agentRow.0.envRow.0.source", "user");
    source.setAttribute("data-ac-role", "status");
    source.setAttribute("data-ac-env-source", "user");
    source.setAttribute("data-ac-agent-id", "codex");
    source.setAttribute("data-ac-agent-index", "0");
    source.setAttribute("data-ac-agent-command", "codex");
    source.setAttribute("data-ac-profile-letter", "B");
    source.setAttribute("data-ac-requested-profile", "B");
    source.setAttribute("data-ac-effective-profile", "A");
    source.setAttribute("data-ac-configured", "false");
    source.setAttribute("data-ac-value", "AIza123456789012345678901234567890");
    source.setAttribute("data-ac-token", "abcdefghijklmnopqrstuvwxyz1234567890");

    const response = await executeAutomationRequest(
      "main",
      request("query", "settings.agentRow.0.envRow.0.source"),
    );

    expect(response.ok).toBe(true);
    if (!response.ok) throw new Error(response.message);
    expect(response.target.text).toBe("");
    expect(response.target.metadata).toEqual({
      agentId: "codex",
      agentIndex: "0",
      agentCommand: "codex",
      profileLetter: "B",
      requestedProfile: "B",
      effectiveProfile: "A",
      configured: "false",
      envSource: "user",
    });
    expect(response.target.metadata).not.toHaveProperty("value");
    expect(response.target.metadata).not.toHaveProperty("token");
  });

  it("briefly retries queries for asynchronously rendered targets", async () => {
    window.setTimeout(() => {
      addTarget("button", "settings.agent.addCustom", "+ Custom Agent");
    }, 10);

    const response = await executeAutomationRequest(
      "main",
      request("query", "settings.agent.addCustom"),
    );

    expect(response.ok).toBe(true);
    if (!response.ok) throw new Error(response.message);
    expect(response.target.testId).toBe("settings.agent.addCustom");
  });

  it("does not return a retry query success after the request expires", async () => {
    vi.useFakeTimers();
    window.setTimeout(() => {
      addTarget("button", "settings.agent.late", "Late target");
    }, 10);

    const responsePromise = executeAutomationRequest(
      "main",
      request("query", "settings.agent.late", undefined, Date.now() + 5),
    );

    await vi.advanceTimersByTimeAsync(5);
    const response = await responsePromise;

    expect(response.ok).toBe(false);
    if (response.ok) throw new Error("expected timeout");
    expect(response.error).toBe("timeout");

    await vi.advanceTimersByTimeAsync(5);
  });

  it("sets input values and dispatches input plus change", async () => {
    const input = addTarget("input", "onboarding.custom.command");
    topmostElement = input;
    const onInput = vi.fn();
    const onChange = vi.fn();
    input.addEventListener("input", onInput);
    input.addEventListener("change", onChange);

    const response = await executeAutomationRequest(
      "main",
      request("setValue", "onboarding.custom.command", "codex"),
    );

    expect(response.ok).toBe(true);
    expect(input.value).toBe("codex");
    expect(onInput).toHaveBeenCalledTimes(1);
    expect(onChange).toHaveBeenCalledTimes(1);
  });

  it("types text through textareas for terminal automation input", async () => {
    const textarea = makeVisible(document.createElement("textarea"));
    textarea.setAttribute("data-ac-testid", "terminal.input");
    document.body.append(textarea);
    topmostElement = textarea;

    const response = await executeAutomationRequest(
      "terminal",
      request("typeText", "terminal.input", "status\n"),
    );

    expect(response.ok).toBe(true);
    if (!response.ok) throw new Error(response.message);
    expect(textarea.value).toBe("status\n");
  });

  it("does not click when the request expires before mutation", async () => {
    const button = addTarget("button", "expired.click", "Expired");
    topmostElement = button;
    const onClick = vi.fn();
    const focus = vi.spyOn(button, "focus");
    button.addEventListener("click", onClick);

    const response = await executeAutomationRequest(
      "main",
      request("click", "expired.click", undefined, Date.now() - 1),
    );

    expect(response.ok).toBe(false);
    if (response.ok) throw new Error("expected timeout");
    expect(response.error).toBe("timeout");
    expect(response.diagnostics?.expiresAtUnixMs).toBeLessThanOrEqual(Date.now());
    expect(response.available?.map((target) => target.testId)).toContain("expired.click");
    expect(onClick).not.toHaveBeenCalled();
    expect(focus).not.toHaveBeenCalled();
  });

  it("does not context-click when the request expires before mutation", async () => {
    const target = addTarget("div", "expired.context", "Expired");
    topmostElement = target;
    const onContextMenu = vi.fn();
    const focus = vi.spyOn(target, "focus");
    target.addEventListener("contextmenu", onContextMenu);

    const response = await executeAutomationRequest(
      "main",
      request("contextClick", "expired.context", undefined, Date.now() - 1),
    );

    expect(response.ok).toBe(false);
    if (response.ok) throw new Error("expected timeout");
    expect(response.error).toBe("timeout");
    expect(response.diagnostics?.expiresAtUnixMs).toBeLessThanOrEqual(Date.now());
    expect(response.available?.map((availableTarget) => availableTarget.testId)).toContain(
      "expired.context",
    );
    expect(onContextMenu).not.toHaveBeenCalled();
    expect(focus).not.toHaveBeenCalled();
  });

  it("does not set values when the request expires before mutation", async () => {
    const input = addTarget("input", "expired.set");
    topmostElement = input;
    const onInput = vi.fn();
    const onChange = vi.fn();
    const focus = vi.spyOn(input, "focus");
    input.value = "before";
    input.addEventListener("input", onInput);
    input.addEventListener("change", onChange);

    const response = await executeAutomationRequest(
      "main",
      request("setValue", "expired.set", "after", Date.now() - 1),
    );

    expect(response.ok).toBe(false);
    if (response.ok) throw new Error("expected timeout");
    expect(response.error).toBe("timeout");
    expect(response.diagnostics?.expiresAtUnixMs).toBeLessThanOrEqual(Date.now());
    expect(input.value).toBe("before");
    expect(onInput).not.toHaveBeenCalled();
    expect(onChange).not.toHaveBeenCalled();
    expect(focus).not.toHaveBeenCalled();
  });

  it.each([
    ["click", "button"],
    ["contextClick", "div"],
    ["hover", "button"],
  ] as const)("checks expiry immediately before %s dispatch", async (action, tag) => {
    const target = addTarget(tag, `late.${action}`, "Late");
    topmostElement = target;
    const events: string[] = [];
    for (const type of ["click", "contextmenu", "pointerover", "mouseover"]) {
      target.addEventListener(type, () => events.push(type));
    }
    const focus = vi.spyOn(target, "focus");
    const now = vi.spyOn(Date, "now");
    now.mockReturnValueOnce(100).mockReturnValueOnce(100).mockReturnValue(101);

    const response = await executeAutomationRequest(
      "main",
      request(action, `late.${action}`, undefined, 101),
    );

    expect(response.ok).toBe(false);
    if (response.ok) throw new Error("expected timeout");
    expect(response.error).toBe("timeout");
    expect(events).toEqual([]);
    expect(focus).not.toHaveBeenCalled();
  });

  it("reports an obscured target with a null topmost when the hit test finds nothing", async () => {
    addTarget("button", "nothing.on.top", "Target");
    topmostElement = null;

    const response = await executeAutomationRequest("main", request("click", "nothing.on.top"));

    expect(response.ok).toBe(false);
    if (response.ok) throw new Error("expected target_obscured");
    expect(response.error).toBe("target_obscured");
    expect(response.diagnostics?.topmost).toBeNull();
  });

  it("reports unsupported actions after the target checks pass", async () => {
    const target = addTarget("button", "unsupported.target", "Target");
    topmostElement = target;

    const response = await executeAutomationRequest(
      "main",
      request("doubleClick" as UiAutomationAction, "unsupported.target"),
    );

    expect(response.ok).toBe(false);
    if (response.ok) throw new Error("expected unsupported_action");
    expect(response.error).toBe("unsupported_action");
    expect(response.message).toBe('Unsupported automation action "doubleClick".');
    expect(response.available?.map((t) => t.testId)).toContain("unsupported.target");
  });

  it("reports missing selectors with available targets", async () => {
    addTarget("button", "onboarding.modal", "Welcome");

    const response = await executeAutomationRequest(
      "main",
      request("query", "onboarding.agentPreset.codex"),
    );

    expect(response.ok).toBe(false);
    if (response.ok) throw new Error("expected missing_selector");
    expect(response.error).toBe("missing_selector");
    expect(response.available?.map((target) => target.testId)).toContain("onboarding.modal");
  });

  it("reports duplicate selectors and does not click either target", async () => {
    const first = addTarget("button", "duplicate.target", "First");
    const second = addTarget("button", "duplicate.target", "Second");
    topmostElement = first;
    const onFirstClick = vi.fn();
    const onSecondClick = vi.fn();
    first.addEventListener("click", onFirstClick);
    second.addEventListener("click", onSecondClick);

    const response = await executeAutomationRequest("main", request("click", "duplicate.target"));

    expect(response.ok).toBe(false);
    if (response.ok) throw new Error("expected duplicate_selector");
    expect(response.error).toBe("duplicate_selector");
    expect(response.available).toHaveLength(2);
    expect(onFirstClick).not.toHaveBeenCalled();
    expect(onSecondClick).not.toHaveBeenCalled();
  });

  it("reports hidden targets", async () => {
    const button = addTarget("button", "hidden.target", "Hidden");
    button.style.visibility = "hidden";

    const response = await executeAutomationRequest("main", request("query", "hidden.target"));

    expect(response.ok).toBe(false);
    if (response.ok) throw new Error("expected target_hidden");
    expect(response.error).toBe("target_hidden");
  });

  it("reports disabled action targets", async () => {
    const button = addTarget("button", "disabled.target", "Disabled");
    button.disabled = true;
    topmostElement = button;

    const response = await executeAutomationRequest("main", request("click", "disabled.target"));

    expect(response.ok).toBe(false);
    if (response.ok) throw new Error("expected target_disabled");
    expect(response.error).toBe("target_disabled");
  });

  it("reports data-ac-state disabled action targets", async () => {
    const button = addTarget("button", "state.disabled.target", "Disabled");
    button.setAttribute("data-ac-state", "disabled");
    topmostElement = button;

    const response = await executeAutomationRequest(
      "main",
      request("click", "state.disabled.target"),
    );

    expect(response.ok).toBe(false);
    if (response.ok) throw new Error("expected target_disabled");
    expect(response.error).toBe("target_disabled");
  });

  it("reports obscured action targets", async () => {
    addTarget("button", "covered.target", "Covered");
    const blocker = addTarget("div", "dialog.blocker", "Modal");
    blocker.setAttribute("data-ac-role", "dialog");
    topmostElement = blocker;

    const response = await executeAutomationRequest("main", request("click", "covered.target"));

    expect(response.ok).toBe(false);
    if (response.ok) throw new Error("expected target_obscured");
    expect(response.error).toBe("target_obscured");
    expect(response.diagnostics?.topmost?.testId).toBe("dialog.blocker");
  });

  it("finds targets outside #root for portal-rendered surfaces", async () => {
    const root = document.createElement("div");
    root.id = "root";
    document.body.append(root);
    const menuItem = addTarget("button", "menu.session.restart", "Restart Session");

    const response = await executeAutomationRequest(
      "main",
      request("query", "menu.session.restart"),
    );

    expect(response.ok).toBe(true);
    if (!response.ok) throw new Error(response.message);
    expect(response.target.testId).toBe("menu.session.restart");
    expect(root.contains(menuItem)).toBe(false);
  });

  it("includes text for telemetry roles used by automation assertions", async () => {
    const metric = addTarget("div", "resourceMonitor.summary.appPrivateBytes", "120 MB");
    metric.setAttribute("data-ac-role", "metric");
    const group = addTarget("div", "resourceMonitor.group.session-1", "cap-one running");
    group.setAttribute("data-ac-role", "group");

    const response = await executeAutomationRequest(
      "resource-monitor",
      request("query", "resourceMonitor.summary.appPrivateBytes"),
    );

    expect(response.ok).toBe(true);
    if (!response.ok) throw new Error(response.message);
    expect(response.target.text).toBe("120 MB");

    const groupResponse = await executeAutomationRequest(
      "resource-monitor",
      request("query", "resourceMonitor.group.session-1"),
    );

    expect(groupResponse.ok).toBe(true);
    if (!groupResponse.ok) throw new Error(groupResponse.message);
    expect(groupResponse.target.text).toBe("cap-one running");
  });

  it("traverses open shadow roots and redacts input text", async () => {
    const host = document.createElement("div");
    document.body.append(host);
    const shadow = host.attachShadow({ mode: "open" });
    const input = makeVisible(document.createElement("input"));
    input.setAttribute("data-ac-testid", "shadow.secret");
    input.value = "AIza123456789012345678901234567890";
    shadow.append(input);

    const response = await executeAutomationRequest("main", request("query", "shadow.secret"));

    expect(response.ok).toBe(true);
    if (!response.ok) throw new Error(response.message);
    expect(response.target.testId).toBe("shadow.secret");
    expect(response.target.text).toBe("");
  });
});
