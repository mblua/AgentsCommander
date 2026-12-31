import {
  AutomationAPI,
  onUiAutomationRequest,
  type UiTerminalOperation,
} from "./ipc";
import { isQuestionsPage, isTauri } from "./platform";
import type {
  UiAutomationAction,
  UiAutomationDiagnostics,
  UiAutomationRequest,
  UiAutomationResponse,
  UiAutomationTarget,
  UiAutomationTargetRect,
  UiTerminalAutomationTarget,
} from "./types";

const MAX_AVAILABLE_TARGETS = 50;
const MAX_SNAPSHOT_TEXT = 120;
const MISSING_SELECTOR_RETRY_MS = 250;
const MISSING_SELECTOR_RETRY_INTERVAL_MS = 25;
const REDACTED_TEXT = "[redacted]";

const SAFE_METADATA_ATTRIBUTES = [
  ["data-ac-agent-id", "agentId"],
  ["data-ac-agent-index", "agentIndex"],
  ["data-ac-agent-command", "agentCommand"],
  ["data-ac-command", "command"],
  ["data-ac-profile-letter", "profileLetter"],
  ["data-ac-requested-profile", "requestedProfile"],
  ["data-ac-effective-profile", "effectiveProfile"],
  ["data-ac-configured", "configured"],
  ["data-ac-env-source", "envSource"],
  ["data-ac-detail", "detail"],
] as const;

type AnyUiAutomationRequest = UiAutomationRequest<UiAutomationAction>;
type AnyUiAutomationResponse = UiAutomationResponse<UiAutomationAction>;
type UiAutomationErrorCode = Extract<AnyUiAutomationResponse, { ok: false }>["error"];

let started = false;

let hoveredElement: HTMLElement | null = null;
let hoveredChain: HTMLElement[] = [];

type ClientPoint = { clientX: number; clientY: number };
/** The one emulated mouse button: set by `down`, cleared by `up`/`cancel`. */
let pointerDown: ({ source: HTMLElement } & ClientPoint) | null = null;

async function resolveAutomationWindowLabel(explicit?: string): Promise<string> {
  if (explicit) return explicit;
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  return getCurrentWindow().label;
}

export async function initAutomationBridge(windowLabel?: string): Promise<void> {
  if (started || (!isTauri && !isQuestionsPage)) return;

  const enabled = await AutomationAPI.enabled().catch(() => false);
  if (enabled !== true) return;

  const resolvedWindowLabel = await resolveAutomationWindowLabel(windowLabel);
  await onUiAutomationRequest((request) => {
    if (request.window !== resolvedWindowLabel) return;

    void executeAutomationRequest(resolvedWindowLabel, request)
      .then((response) => AutomationAPI.complete(response))
      .catch((error) => {
        console.error("[automation] failed to complete request:", error);
      });
  });

  started = true;
  await AutomationAPI.frontendReady(resolvedWindowLabel).catch((error) => {
    console.error("[automation] frontend readiness failed:", error);
  });
}

export function resetAutomationBridgeForTests(): void {
  started = false;
  hoveredElement = null;
  hoveredChain = [];
  pointerDown = null;
  AutomationAPI.resetTerminalControllerForTests();
}

export function executeAutomationRequest(
  windowLabel: string,
  request: UiAutomationRequest<"terminal">,
): Promise<UiAutomationResponse<"terminal">>;
export function executeAutomationRequest(
  windowLabel: string,
  request: UiAutomationRequest,
): Promise<UiAutomationResponse>;
export function executeAutomationRequest(
  windowLabel: string,
  request: AnyUiAutomationRequest,
): Promise<UiAutomationResponse>;
export async function executeAutomationRequest(
  windowLabel: string,
  request: AnyUiAutomationRequest,
): Promise<AnyUiAutomationResponse> {
  try {
    return await executeAutomationRequestInner(windowLabel, request);
  } catch (error) {
    return errorResponse(
      windowLabel,
      request,
      "automation_bridge_exception",
      error instanceof Error ? error.message : String(error),
    );
  }
}

async function executeAutomationRequestInner(
  windowLabel: string,
  request: AnyUiAutomationRequest,
): Promise<AnyUiAutomationResponse> {
  const diagnostics = baseDiagnostics();
  const expiredBeforeQuery = expiredRequestResponse(windowLabel, request, diagnostics);
  if (expiredBeforeQuery) return expiredBeforeQuery;

  const terminalOperation =
    request.action === "terminal" ? parseUiTerminalOperation(request.value) : null;
  // Stage order is fixed (validate, resolve, interactable, dispatch) so the
  // error that wins when several apply never changes.
  const invalid = await validateRequestValue(windowLabel, request, diagnostics, terminalOperation);
  if (invalid) return invalid;

  const resolved = await resolveSingleTarget(windowLabel, request, diagnostics);
  if ("response" in resolved) return resolved.response;
  const { element } = resolved;

  const blocked = checkTargetInteractable(windowLabel, request, element, diagnostics);
  if (blocked) return blocked;

  return dispatchAction(windowLabel, request, element, diagnostics, terminalOperation);
}

async function validateRequestValue(
  windowLabel: string,
  request: AnyUiAutomationRequest,
  diagnostics: UiAutomationDiagnostics,
  terminalOperation: UiTerminalOperation | null,
): Promise<AnyUiAutomationResponse | null> {
  if (request.action === "terminal" && terminalOperation === null) {
    return errorResponse(
      windowLabel,
      request,
      "value_not_supported",
      `Automation action "terminal" requires a canonical terminal operation (got ${JSON.stringify(request.value ?? null)}).`,
      availableTargets(),
      diagnostics,
    );
  }

  if (request.action === "pointer" || request.action === "key") {
    return validateInputRequest(windowLabel, request, diagnostics);
  }

  if (request.action === "hover") {
    if (request.value != null && request.value !== "leave") {
      return errorResponse(
        windowLabel,
        request,
        "value_not_supported",
        `Automation action "hover" accepts no value other than "leave" (got "${request.value}").`,
        availableTargets(),
        diagnostics,
      );
    }

    if (request.value === "leave") {
      const target = hoveredElement ? snapshotTarget(hoveredElement) : emptyHoverTarget();
      const hover = dispatchHoverLeave();
      await settleAfterDomMutation();
      return successResponse(windowLabel, request, target, { ...diagnostics, hover });
    }
  }

  return null;
}

async function resolveSingleTarget(
  windowLabel: string,
  request: AnyUiAutomationRequest,
  diagnostics: UiAutomationDiagnostics,
): Promise<{ element: HTMLElement } | { response: AnyUiAutomationResponse }> {
  const matches = await queryAutomationTargetsWithBriefRetry(request);
  const expiredAfterQuery = expiredRequestResponse(windowLabel, request, diagnostics);
  if (expiredAfterQuery) return { response: expiredAfterQuery };

  if (matches.length === 0) {
    return {
      response: errorResponse(
        windowLabel,
        request,
        "missing_selector",
        `No automation target matched data-ac-testid="${request.selector}" in window "${windowLabel}".`,
        availableTargets(),
        diagnostics,
      ),
    };
  }

  if (matches.length > 1) {
    return {
      response: errorResponse(
        windowLabel,
        request,
        "duplicate_selector",
        `Multiple automation targets matched data-ac-testid="${request.selector}" in window "${windowLabel}".`,
        matches.map((element) => snapshotTarget(element)),
        diagnostics,
      ),
    };
  }

  const element = matches[0]!; // matches.length === 0 returned above.
  if (!isElementVisible(element)) {
    return {
      response: errorResponse(
        windowLabel,
        request,
        "target_hidden",
        `Automation target "${request.selector}" is hidden in window "${windowLabel}".`,
        availableTargets(),
        diagnostics,
      ),
    };
  }
  return { element };
}

function checkTargetInteractable(
  windowLabel: string,
  request: AnyUiAutomationRequest,
  element: HTMLElement,
  diagnostics: UiAutomationDiagnostics,
): AnyUiAutomationResponse | null {
  if (request.action === "query") {
    return successResponse(windowLabel, request, snapshotTarget(element), diagnostics);
  }

  const pointerMove = request.action === "pointer" && request.value?.startsWith("move") === true;
  if (request.action !== "hover" && !pointerMove && isElementDisabled(element)) {
    return errorResponse(
      windowLabel,
      request,
      "target_disabled",
      `Automation target "${request.selector}" is disabled in window "${windowLabel}".`,
      availableTargets(),
      diagnostics,
    );
  }

  const topmost = pointerMove || request.action === "key"
    ? { ok: true as const }
    : topmostElementAtCenter(element);
  if (!topmost.ok) {
    return errorResponse(
      windowLabel,
      request,
      "target_obscured",
      `Automation target "${request.selector}" is obscured in window "${windowLabel}".`,
      availableTargets(),
      { ...diagnostics, topmost: topmost.element ? snapshotTarget(topmost.element) : null },
    );
  }

  return null;
}

async function dispatchAction(
  windowLabel: string,
  request: AnyUiAutomationRequest,
  element: HTMLElement,
  diagnostics: UiAutomationDiagnostics,
  terminalOperation: UiTerminalOperation | null,
): Promise<AnyUiAutomationResponse> {
  switch (request.action) {
    case "terminal":
      return runTerminalAction(windowLabel, request, element, diagnostics, terminalOperation!);
    case "hover":
      return runHoverAction(windowLabel, request, element, diagnostics);
    case "click":
      return runFocusedAction(windowLabel, request, element, diagnostics, () => element.click());
    case "contextClick":
      return runFocusedAction(windowLabel, request, element, diagnostics, () => {
        element.dispatchEvent(createContextMenuEvent(element, elementCenterPoint(element)));
      });
    case "setValue":
    case "typeText":
      return setElementValue(windowLabel, request, element, diagnostics);
    case "pointer":
      return runPointerAction(windowLabel, request, element, diagnostics);
    case "key":
      return runKeyAction(windowLabel, request, element, diagnostics);
    default:
      return errorResponse(
        windowLabel,
        request,
        "unsupported_action",
        `Unsupported automation action "${request.action as UiAutomationAction}".`,
        availableTargets(),
        diagnostics,
      );
  }
}

function runTerminalAction(
  windowLabel: string,
  request: AnyUiAutomationRequest,
  element: HTMLElement,
  diagnostics: UiAutomationDiagnostics,
  terminalOperation: UiTerminalOperation,
): AnyUiAutomationResponse {
  const prefix = "terminal.session.";
  const sessionId = request.selector.startsWith(prefix)
    ? request.selector.slice(prefix.length)
    : null;
  if (
    sessionId === null ||
    !validUiTerminalSessionId(sessionId) ||
    element.dataset.acTestid !== request.selector ||
    element.dataset.acSessionId !== sessionId
  ) {
    return errorResponse(
      windowLabel,
      request,
      "terminal_target_mismatch",
      `Automation terminal target "${request.selector}" did not match its session metadata.`,
      availableTargets(),
      diagnostics,
    );
  }

  const expired = expiredMutationResponse(windowLabel, request, diagnostics);
  if (expired) return expired;

  const result = AutomationAPI.executeTerminalController({
    element,
    sessionId,
    operation: terminalOperation,
  });
  if (result === null) {
    return errorResponse(
      windowLabel,
      request,
      "terminal_controller_unavailable",
      "No live terminal controller is registered in this WebView.",
      availableTargets(),
      diagnostics,
    );
  }
  if (!result.ok) {
    return errorResponse(
      windowLabel,
      request,
      result.error,
      result.message,
      availableTargets(),
      diagnostics,
    );
  }

  return terminalSuccessResponse(windowLabel, request, result.target, diagnostics);
}

async function runHoverAction(
  windowLabel: string,
  request: AnyUiAutomationRequest,
  element: HTMLElement,
  diagnostics: UiAutomationDiagnostics,
): Promise<AnyUiAutomationResponse> {
  const expired = expiredMutationResponse(windowLabel, request, diagnostics);
  if (expired) return expired;

  const hover = dispatchHoverEnter(element);
  await settleAfterDomMutation();
  return successResponse(windowLabel, request, snapshotTarget(element), {
    ...diagnostics,
    hover,
  });
}

// click and contextClick: expiry check, focus, the action's own dispatch,
// settle, then snapshot.
async function runFocusedAction(
  windowLabel: string,
  request: AnyUiAutomationRequest,
  element: HTMLElement,
  diagnostics: UiAutomationDiagnostics,
  dispatch: () => void,
): Promise<AnyUiAutomationResponse> {
  const expired = expiredMutationResponse(windowLabel, request, diagnostics);
  if (expired) return expired;
  element.focus();
  dispatch();
  await settleAfterDomMutation();
  return successResponse(windowLabel, request, snapshotTarget(element), diagnostics);
}

async function setElementValue(
  windowLabel: string,
  request: AnyUiAutomationRequest,
  element: HTMLElement,
  diagnostics: UiAutomationDiagnostics,
): Promise<AnyUiAutomationResponse> {
  if (
    !(element instanceof HTMLInputElement) &&
    !(element instanceof HTMLTextAreaElement) &&
    !(element instanceof HTMLSelectElement)
  ) {
    return errorResponse(
      windowLabel,
      request,
      "value_not_supported",
      `Automation target "${request.selector}" does not support setValue.`,
      availableTargets(),
      diagnostics,
    );
  }

  const expired = expiredMutationResponse(windowLabel, request, diagnostics);
  if (expired) return expired;

  element.focus();
  element.value = request.value ?? "";
  element.dispatchEvent(new Event("input", { bubbles: true }));
  element.dispatchEvent(new Event("change", { bubbles: true }));
  await settleAfterDomMutation();
  return successResponse(windowLabel, request, snapshotTarget(element), diagnostics);
}

async function settleAfterDomMutation(): Promise<void> {
  await Promise.resolve();
  await new Promise<void>((resolve) => window.setTimeout(resolve, 0));
}

function expiredMutationResponse(
  windowLabel: string,
  request: AnyUiAutomationRequest,
  diagnostics: UiAutomationDiagnostics,
): AnyUiAutomationResponse | null {
  return expiredRequestResponse(windowLabel, request, diagnostics);
}

function expiredRequestResponse(
  windowLabel: string,
  request: AnyUiAutomationRequest,
  diagnostics: UiAutomationDiagnostics,
): AnyUiAutomationResponse | null {
  const nowUnixMs = Date.now();
  if (!requestExpired(request, nowUnixMs)) return null;

  return errorResponse(
    windowLabel,
    request,
    "timeout",
    `Automation request "${request.requestId}" expired before the frontend could complete "${request.action}".`,
    availableTargets(),
    {
      ...diagnostics,
      expiresAtUnixMs: request.expiresAtUnixMs ?? null,
      nowUnixMs,
    },
  );
}

function requestExpired(request: AnyUiAutomationRequest, nowUnixMs: number): boolean {
  return typeof request.expiresAtUnixMs === "number" && request.expiresAtUnixMs <= nowUnixMs;
}

function successResponse(
  windowLabel: string,
  request: AnyUiAutomationRequest,
  target: UiAutomationTarget,
  diagnostics?: UiAutomationDiagnostics,
): AnyUiAutomationResponse {
  return {
    ok: true,
    requestId: request.requestId,
    window: windowLabel,
    action: request.action as Exclude<UiAutomationAction, "terminal">,
    selector: request.selector,
    target,
    diagnostics,
  };
}

function terminalSuccessResponse(
  windowLabel: string,
  request: AnyUiAutomationRequest,
  target: UiTerminalAutomationTarget,
  diagnostics?: UiAutomationDiagnostics,
): AnyUiAutomationResponse {
  return {
    ok: true,
    requestId: request.requestId,
    window: windowLabel,
    action: "terminal",
    selector: request.selector,
    target,
    diagnostics,
  };
}

const UI_TERMINAL_UNSIGNED_VALUE = /^(?:0|[1-9]\d*)$/;
const UI_TERMINAL_SIGNED_VALUE = /^(?:0|[1-9]\d*|-[1-9]\d*)$/;
const UI_TERMINAL_CONTROL_CHARACTER = /\p{Cc}/u;

function parseUiTerminalOperation(
  value: string | null | undefined,
): UiTerminalOperation | null {
  if (value === "query" || value === "top" || value === "bottom") {
    return { kind: value };
  }
  if (typeof value !== "string") return null;

  const variants = [
    ["line:", "line", UI_TERMINAL_UNSIGNED_VALUE],
    ["lines:", "lines", UI_TERMINAL_SIGNED_VALUE],
    ["pages:", "pages", UI_TERMINAL_SIGNED_VALUE],
  ] as const;
  for (const [prefix, kind, grammar] of variants) {
    if (!value.startsWith(prefix)) continue;
    const operand = value.slice(prefix.length);
    if (!grammar.test(operand)) return null;
    const parsed = Number(operand);
    if (!Number.isInteger(parsed) || parsed < -2147483648 || parsed > 2147483647) {
      return null;
    }
    if (kind === "line" && parsed < 0) return null;
    return { kind, value: parsed };
  }
  return null;
}

function validUiTerminalSessionId(sessionId: string): boolean {
  const byteLength = new TextEncoder().encode(sessionId).byteLength;
  return (
    byteLength >= 1 &&
    byteLength <= 256 &&
    !UI_TERMINAL_CONTROL_CHARACTER.test(sessionId)
  );
}

function errorResponse(
  windowLabel: string,
  request: AnyUiAutomationRequest,
  error: UiAutomationErrorCode,
  message: string,
  available?: UiAutomationTarget[],
  diagnostics?: UiAutomationDiagnostics,
): AnyUiAutomationResponse {
  return {
    ok: false,
    requestId: request.requestId,
    window: windowLabel,
    action: request.action,
    selector: request.selector,
    error,
    message,
    available,
    diagnostics,
  };
}

function queryAutomationTargets(testId: string): HTMLElement[] {
  const selector = `[data-ac-testid="${cssEscape(testId)}"]`;
  return queryAcrossOpenRoots(selector);
}

async function queryAutomationTargetsWithBriefRetry(
  request: AnyUiAutomationRequest,
): Promise<HTMLElement[]> {
  let matches = queryAutomationTargets(request.selector);
  if (matches.length > 0) return matches;

  const retryMs = missingSelectorRetryBudgetMs(request);
  if (retryMs <= 0) return matches;

  const deadline = Date.now() + retryMs;
  while (Date.now() < deadline) {
    const nowUnixMs = Date.now();
    if (requestExpired(request, nowUnixMs)) return [];
    const remainingBudgetMs = deadline - nowUnixMs;
    const remainingExpiryMs = requestExpiryRemainingMs(request, nowUnixMs);
    const sleepMs = Math.min(
      MISSING_SELECTOR_RETRY_INTERVAL_MS,
      remainingBudgetMs,
      remainingExpiryMs ?? MISSING_SELECTOR_RETRY_INTERVAL_MS,
    );

    await new Promise<void>((resolve) =>
      window.setTimeout(resolve, sleepMs),
    );
    if (requestExpired(request, Date.now())) return [];

    matches = queryAutomationTargets(request.selector);
    if (matches.length > 0) return matches;
  }

  return matches;
}

function missingSelectorRetryBudgetMs(request: AnyUiAutomationRequest): number {
  if (typeof request.expiresAtUnixMs !== "number") return MISSING_SELECTOR_RETRY_MS;
  return Math.max(0, Math.min(MISSING_SELECTOR_RETRY_MS, request.expiresAtUnixMs - Date.now()));
}

function requestExpiryRemainingMs(
  request: AnyUiAutomationRequest,
  nowUnixMs: number,
): number | null {
  if (typeof request.expiresAtUnixMs !== "number") return null;
  return Math.max(0, request.expiresAtUnixMs - nowUnixMs);
}

function availableTargets(): UiAutomationTarget[] {
  return queryAcrossOpenRoots("[data-ac-testid]")
    .map((element) => snapshotTarget(element))
    .sort((a, b) => a.testId.localeCompare(b.testId))
    .slice(0, MAX_AVAILABLE_TARGETS);
}

function queryAcrossOpenRoots(selector: string): HTMLElement[] {
  const matches: HTMLElement[] = [];
  const visit = (root: Document | ShadowRoot) => {
    matches.push(...Array.from(root.querySelectorAll<HTMLElement>(selector)));
    for (const element of Array.from(root.querySelectorAll<HTMLElement>("*"))) {
      if (element.shadowRoot) {
        visit(element.shadowRoot);
      }
    }
  };

  visit(document);
  return matches;
}

function cssEscape(value: string): string {
  const css = globalThis.CSS as { escape?: (value: string) => string } | undefined;
  if (css?.escape) return css.escape(value);
  return value.replaceAll("\\", String.raw`\\`).replaceAll("\"", String.raw`\"`);
}

function snapshotTarget(element: HTMLElement): UiAutomationTarget {
  return {
    testId: element.dataset.acTestid ?? "",
    role: element.dataset.acRole ?? element.getAttribute("role"),
    state: element.dataset.acState ?? null,
    metadata: snapshotMetadata(element),
    tag: element.tagName.toLowerCase(),
    text: snapshotText(element),
    visible: isElementVisible(element),
    disabled: isElementDisabled(element),
    checked: boolState(element, "checked"),
    selected: boolState(element, "selected"),
    pressed: ariaBool(element, "aria-pressed"),
    expanded: ariaBool(element, "aria-expanded"),
    rect: targetRect(element),
  };
}

function snapshotMetadata(element: HTMLElement): Record<string, string> {
  const metadata: Record<string, string> = {};
  for (const [attribute, key] of SAFE_METADATA_ATTRIBUTES) {
    const raw = element.getAttribute(attribute);
    const value = sanitizeMetadataValue(raw);
    if (value !== null) {
      metadata[key] = value;
    }
  }
  return metadata;
}

function sanitizeMetadataValue(value: string | null): string | null {
  if (value === null) return null;
  const normalized = redactSnapshotText(value.replace(/\s+/g, " ").trim());
  if (!normalized) return null;
  return normalized.slice(0, MAX_SNAPSHOT_TEXT);
}

function snapshotText(element: HTMLElement): string {
  if (element instanceof HTMLInputElement || element instanceof HTMLTextAreaElement) {
    return "";
  }

  if ("acValue" in element.dataset || "acToken" in element.dataset) {
    return "";
  }

  const role = element.dataset.acRole ?? element.getAttribute("role") ?? "";
  const allowText =
    role === "agent-preset" ||
    role === "button" ||
    role === "checkbox" ||
    role === "cell" ||
    role === "group" ||
    role === "metric" ||
    role === "menuitem" ||
    role === "row" ||
    role === "status" ||
    role === "tab" ||
    role === "text" ||
    element instanceof HTMLButtonElement;

  if (!allowText) return "";

  const text = (element.textContent ?? "").replace(/\s+/g, " ").trim();
  return redactSnapshotText(text).slice(0, MAX_SNAPSHOT_TEXT);
}

function redactSnapshotText(text: string): string {
  return text
    .replace(/AIza[0-9A-Za-z_-]{20,}/g, REDACTED_TEXT)
    .replace(/\b[A-Za-z0-9_=-]{32,}\b/g, REDACTED_TEXT);
}

function boolState(element: HTMLElement, state: "checked" | "selected"): boolean | null {
  if (state === "checked") {
    if (element instanceof HTMLInputElement && ["checkbox", "radio"].includes(element.type)) {
      return element.checked;
    }
    return ariaBool(element, "aria-checked");
  }

  if (element instanceof HTMLOptionElement) {
    return element.selected;
  }
  return ariaBool(element, "aria-selected");
}

function ariaBool(element: HTMLElement, attr: string): boolean | null {
  const value = element.getAttribute(attr);
  if (value === "true") return true;
  if (value === "false") return false;
  return null;
}

function isElementDisabled(element: HTMLElement): boolean {
  if (
    (element instanceof HTMLButtonElement ||
      element instanceof HTMLInputElement ||
      element instanceof HTMLSelectElement ||
      element instanceof HTMLTextAreaElement) &&
    element.disabled
  ) {
    return true;
  }

  return element.getAttribute("aria-disabled") === "true" ||
    element.dataset.acState === "disabled";
}

function isElementVisible(element: HTMLElement): boolean {
  if (isTreeHidden(element)) return false;
  const rects = element.getClientRects();
  if (rects.length === 0) return false;
  const rect = element.getBoundingClientRect();
  return rect.width > 0 && rect.height > 0;
}

function isTreeHidden(element: HTMLElement): boolean {
  let current: HTMLElement | null = element;
  while (current) {
    if (
      current.hidden ||
      current.hasAttribute("inert") ||
      current.getAttribute("aria-hidden") === "true"
    ) {
      return true;
    }

    const style = window.getComputedStyle(current);
    if (style.display === "none" || style.visibility === "hidden") {
      return true;
    }

    current = parentElementOrHost(current);
  }

  return false;
}

function parentElementOrHost(element: HTMLElement): HTMLElement | null {
  if (element.parentElement) return element.parentElement;
  const root = element.getRootNode();
  if (root instanceof ShadowRoot && root.host instanceof HTMLElement) {
    return root.host;
  }
  return null;
}

function elementCenterPoint(element: HTMLElement): { clientX: number; clientY: number } {
  const rect = element.getBoundingClientRect();
  return {
    clientX: rect.x + rect.width / 2,
    clientY: rect.y + rect.height / 2,
  };
}

function createContextMenuEvent(
  element: HTMLElement,
  point: { clientX: number; clientY: number },
): MouseEvent {
  const eventView = element.ownerDocument.defaultView ?? window;
  const eventInit: MouseEventInit = {
    bubbles: true,
    cancelable: true,
    composed: true,
    button: 2,
    buttons: 2,
    clientX: point.clientX,
    clientY: point.clientY,
    screenX: Math.round(point.clientX),
    screenY: Math.round(point.clientY),
  };

  try {
    return new eventView.MouseEvent("contextmenu", { ...eventInit, view: eventView });
  } catch (error) {
    if (!String(error).includes("member view is not of type Window")) throw error;
    return new eventView.MouseEvent("contextmenu", eventInit);
  }
}

type HoverDiagnostics = NonNullable<UiAutomationDiagnostics["hover"]>;

const HOVER_POINTER_INIT = { pointerId: 1, pointerType: "mouse", isPrimary: true } as const;

function dispatchHoverEnter(to: HTMLElement): HoverDiagnostics {
  const from = hoveredElement;
  const events: string[] = [];

  if (from === to) {
    return { from: testIdOf(from), to: testIdOf(to), changed: false, events };
  }

  const staleFrom = !!from && !from.isConnected;
  const toChain = hoverChain(to);
  const common = from ? firstCommonAncestor(hoveredChain, toChain) : null;

  if (from) {
    dispatchLeaveGroup(from, to, takeUntil(hoveredChain, common), events);
  }
  dispatchEnterGroup(to, staleFrom ? null : from, takeUntil(toChain, common).reverse(), events);

  hoveredElement = to;
  hoveredChain = toChain;
  return {
    from: testIdOf(from),
    to: testIdOf(to),
    changed: true,
    ...(staleFrom ? { staleFrom: true } : {}),
    events,
  };
}

function dispatchHoverLeave(): HoverDiagnostics {
  const from = hoveredElement;
  const events: string[] = [];
  if (!from) {
    return { from: null, to: null, changed: false, reason: "not_hovered", events };
  }

  const staleFrom = !from.isConnected;
  dispatchLeaveGroup(from, null, hoveredChain, events);

  hoveredElement = null;
  hoveredChain = [];
  return {
    from: testIdOf(from),
    to: null,
    changed: true,
    ...(staleFrom ? { staleFrom: true } : {}),
    events,
  };
}

function dispatchLeaveGroup(
  from: HTMLElement,
  to: HTMLElement | null,
  chain: HTMLElement[], // innermost first; detached nodes are dropped on dispatch
  events: string[],
): void {
  const point = elementCenterPoint(to ?? from);
  dispatchHoverEvent(from, "pointerout", point, to, true, true, events);
  for (const node of chain) {
    dispatchHoverEvent(node, "pointerleave", point, to, false, false, events);
  }
  dispatchHoverEvent(from, "mouseout", point, to, true, true, events);
  for (const node of chain) {
    dispatchHoverEvent(node, "mouseleave", point, to, false, false, events);
  }
}

function dispatchEnterGroup(
  to: HTMLElement,
  from: HTMLElement | null,
  chain: HTMLElement[], // outermost first; detached nodes are dropped on dispatch
  events: string[],
): void {
  const point = elementCenterPoint(to);
  dispatchHoverEvent(to, "pointerover", point, from, true, true, events);
  for (const node of chain) {
    dispatchHoverEvent(node, "pointerenter", point, from, false, false, events);
  }
  dispatchHoverEvent(to, "mouseover", point, from, true, true, events);
  for (const node of chain) {
    dispatchHoverEvent(node, "mouseenter", point, from, false, false, events);
  }
}

function dispatchHoverEvent(
  target: HTMLElement,
  type: string,
  point: { clientX: number; clientY: number },
  related: HTMLElement | null,
  bubbles: boolean,
  cancelable: boolean,
  events: string[],
): void {
  if (!target.isConnected) return;
  target.dispatchEvent(createHoverEvent(target, type, point, related, bubbles, cancelable));
  events.push(type);
}

function hoverChain(node: HTMLElement): HTMLElement[] {
  const chain: HTMLElement[] = [];
  let current: HTMLElement | null = node;
  while (current) {
    chain.push(current);
    current = parentElementOrHost(current);
  }
  return chain;
}

function firstCommonAncestor(
  fromChain: HTMLElement[],
  toChain: HTMLElement[],
): HTMLElement | null {
  const toSet = new Set(toChain);
  return fromChain.find((node) => toSet.has(node)) ?? null;
}

function takeUntil(chain: HTMLElement[], stop: HTMLElement | null): HTMLElement[] {
  const index = stop ? chain.indexOf(stop) : -1;
  return index === -1 ? chain.slice() : chain.slice(0, index);
}

function testIdOf(element: HTMLElement | null): string | null {
  return element?.dataset.acTestid ?? null;
}

function emptyHoverTarget(): UiAutomationTarget {
  return {
    testId: "",
    role: null,
    state: null,
    metadata: {},
    tag: "",
    text: "",
    visible: false,
    disabled: false,
    checked: null,
    selected: null,
    pressed: null,
    expanded: null,
    rect: null,
  };
}

function createHoverEvent(
  element: HTMLElement,
  type: string,
  point: { clientX: number; clientY: number },
  related: HTMLElement | null,
  bubbles: boolean,
  cancelable: boolean,
  buttonState?: { button: number; buttons: number },
): MouseEvent {
  const eventView = element.ownerDocument.defaultView ?? window;
  const isPointer = type.startsWith("pointer");
  const view = eventView as unknown as { PointerEvent?: typeof MouseEvent };
  const hasPointerEvent = typeof view.PointerEvent === "function";
  const Ctor = isPointer && hasPointerEvent ? view.PointerEvent! : eventView.MouseEvent;

  const eventInit: MouseEventInit = {
    bubbles,
    cancelable,
    composed: true,
    ...(buttonState ?? { button: isPointer ? -1 : 0, buttons: 0 }),
    relatedTarget: related,
    clientX: point.clientX,
    clientY: point.clientY,
    screenX: Math.round(point.clientX),
    screenY: Math.round(point.clientY),
    ...(isPointer ? HOVER_POINTER_INIT : {}),
  };

  const event = newEventWithView(Ctor, type, eventInit, eventView);
  if (isPointer && !hasPointerEvent) {
    for (const [key, value] of Object.entries(HOVER_POINTER_INIT)) {
      Object.defineProperty(event, key, { value, configurable: true });
    }
  }
  return event;
}

function newEventWithView<E extends Event, I extends EventInit>(
  Ctor: new (type: string, init: I & { view?: Window }) => E,
  type: string,
  init: I,
  eventView: Window,
): E {
  try {
    return new Ctor(type, { ...init, view: eventView });
  } catch (error) {
    if (!String(error).includes("member view is not of type Window")) throw error;
    return new Ctor(type, init);
  }
}

// ---- pointer and key actions ----

type UiPointerOperation = {
  kind: "down" | "move" | "up" | "cancel";
  position: "center" | "top" | "bottom" | null;
};
type UiKeyChord = {
  key: string;
  code: string;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  metaKey: boolean;
};
type PointerDiagnostics = NonNullable<UiAutomationDiagnostics["pointer"]>;

const UI_POINTER_OPERATIONS: Record<string, UiPointerOperation> = {
  down: { kind: "down", position: null },
  move: { kind: "move", position: "center" },
  "move:top": { kind: "move", position: "top" },
  "move:bottom": { kind: "move", position: "bottom" },
  up: { kind: "up", position: null },
  cancel: { kind: "cancel", position: null },
};

const UI_POINTER_EVENTS = {
  down: { type: "pointerdown", button: 0, buttons: 1, cancelable: true },
  move: { type: "pointermove", button: -1, buttons: 1, cancelable: true },
  up: { type: "pointerup", button: 0, buttons: 0, cancelable: true },
  cancel: { type: "pointercancel", button: -1, buttons: 0, cancelable: false },
} as const;

const UI_KEY_CHORD =
  /^(Ctrl\+)?(Alt\+)?(Shift\+)?(Meta\+)?(Escape|Enter|Space|Tab|ArrowUp|ArrowDown|ArrowLeft|ArrowRight|Home|End)$/;

function parseUiPointerOperation(value: string | null | undefined): UiPointerOperation | null {
  if (typeof value !== "string" || !Object.hasOwn(UI_POINTER_OPERATIONS, value)) return null;
  return UI_POINTER_OPERATIONS[value] ?? null;
}

function parseUiKeyChord(value: string | null | undefined): UiKeyChord | null {
  const match = typeof value === "string" ? UI_KEY_CHORD.exec(value) : null;
  if (match?.[5] === undefined) return null;
  const name = match[5];
  return {
    key: name === "Space" ? " " : name,
    code: name,
    ctrlKey: !!match[1],
    altKey: !!match[2],
    shiftKey: !!match[3],
    metaKey: !!match[4],
  };
}

/** Grammar, then the button-state guards; `up`/`cancel` finish here (no target). */
async function validateInputRequest(
  windowLabel: string,
  request: AnyUiAutomationRequest,
  diagnostics: UiAutomationDiagnostics,
): Promise<AnyUiAutomationResponse | null> {
  const operation = request.action === "pointer" ? parseUiPointerOperation(request.value) : null;
  const valid = request.action === "pointer" ? operation !== null : parseUiKeyChord(request.value) !== null;
  if (!valid) {
    return errorResponse(
      windowLabel,
      request,
      "value_not_supported",
      `Automation action "${request.action}" does not accept value ${JSON.stringify(request.value ?? null)}.`,
      availableTargets(),
      diagnostics,
    );
  }
  if (!operation) return null;

  const stateError = pointerStateError(windowLabel, request, diagnostics, operation.kind);
  if (stateError || operation.kind === "down" || operation.kind === "move") return stateError;
  if (request.selector !== "") {
    return errorResponse(
      windowLabel,
      request,
      "value_not_supported",
      `Automation pointer "${operation.kind}" takes no selector (got "${request.selector}").`,
      availableTargets(),
      diagnostics,
    );
  }
  return runPointerRelease(windowLabel, request, diagnostics, operation);
}

function pointerStateError(
  windowLabel: string,
  request: AnyUiAutomationRequest,
  diagnostics: UiAutomationDiagnostics,
  kind: UiPointerOperation["kind"],
): AnyUiAutomationResponse | null {
  const fail = (error: UiAutomationErrorCode, message: string) =>
    errorResponse(windowLabel, request, error, message, availableTargets(), diagnostics);
  if (kind === "down") {
    return pointerDown ? fail("pointer_already_down", "The automation pointer is already down.") : null;
  }
  if (!pointerDown) return fail("pointer_not_down", "The automation pointer is not down.");
  if (pointerDown.source.isConnected) return null;
  pointerDown = null;
  return fail("pointer_source_detached", "The pointer-down source left the document; the pointer was released.");
}

async function runPointerRelease(
  windowLabel: string,
  request: AnyUiAutomationRequest,
  diagnostics: UiAutomationDiagnostics,
  operation: UiPointerOperation,
): Promise<AnyUiAutomationResponse> {
  const expired = expiredMutationResponse(windowLabel, request, diagnostics);
  if (expired) return expired;
  const { source, ...point } = pointerDown!;
  pointerDown = null;
  const result = dispatchPointerEvent(source, null, operation, point);
  await settleAfterDomMutation();
  return observedResponse(windowLabel, request, source, { ...diagnostics, pointer: result.pointer }, result.errors);
}

async function runPointerAction(
  windowLabel: string,
  request: AnyUiAutomationRequest,
  element: HTMLElement,
  diagnostics: UiAutomationDiagnostics,
): Promise<AnyUiAutomationResponse> {
  const operation = parseUiPointerOperation(request.value)!;
  // Re-checked: another request may have changed the button while this one resolved.
  const stateError = pointerStateError(windowLabel, request, diagnostics, operation.kind);
  if (stateError) return stateError;
  const expired = expiredMutationResponse(windowLabel, request, diagnostics);
  if (expired) return expired;

  const down = operation.kind === "down";
  const source = down ? element : pointerDown!.source;
  const point = pointerPoint(element, operation.position);
  pointerDown = { source, ...point };
  const result = dispatchPointerEvent(source, down ? null : element, operation, point);
  await settleAfterDomMutation();
  return observedResponse(windowLabel, request, element, { ...diagnostics, pointer: result.pointer }, result.errors);
}

function pointerPoint(element: HTMLElement, position: UiPointerOperation["position"]): ClientPoint {
  const center = elementCenterPoint(element);
  const rect = element.getBoundingClientRect();
  if (position === "top" && rect.height >= 3) return { clientX: center.clientX, clientY: rect.top + 1 };
  if (position === "bottom" && rect.height >= 3) return { clientX: center.clientX, clientY: rect.bottom - 1 };
  return center;
}

/** Every pointer event goes to the source (capture emulation). */
function dispatchPointerEvent(
  source: HTMLElement,
  at: HTMLElement | null,
  operation: UiPointerOperation,
  point: ClientPoint,
): { pointer: PointerDiagnostics; errors: string[] } {
  const { type, button, buttons, cancelable } = UI_POINTER_EVENTS[operation.kind];
  const event = createHoverEvent(source, type, point, null, true, cancelable, { button, buttons });
  const { defaultPrevented, errors } = dispatchObserved(source, event);
  return {
    pointer: {
      operation: operation.kind,
      position: operation.position,
      pointerId: 1,
      source: testIdOf(source),
      at: at ? testIdOf(at) : null,
      ...point,
      events: [type],
      defaultPrevented,
    },
    errors,
  };
}

async function runKeyAction(
  windowLabel: string,
  request: AnyUiAutomationRequest,
  element: HTMLElement,
  diagnostics: UiAutomationDiagnostics,
): Promise<AnyUiAutomationResponse> {
  const chord = parseUiKeyChord(request.value)!;
  const expired = expiredMutationResponse(windowLabel, request, diagnostics);
  if (expired) return expired;
  element.focus();
  element.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  const focused = document.activeElement === element;
  const eventView = element.ownerDocument.defaultView ?? window;
  const init: KeyboardEventInit = { ...chord, bubbles: true, cancelable: true, composed: true };
  const down = dispatchObserved(element, newEventWithView(eventView.KeyboardEvent, "keydown", init, eventView));
  const up = dispatchObserved(element, newEventWithView(eventView.KeyboardEvent, "keyup", init, eventView));
  await settleAfterDomMutation();
  const key = { ...chord, focused, events: ["keydown", "keyup"], defaultPrevented: down.defaultPrevented };
  return observedResponse(windowLabel, request, element, { ...diagnostics, key }, [...down.errors, ...up.errors]);
}

/** Dispatches while collecting listener exceptions, which the DOM reports as
 *  window "error" events instead of throwing out of dispatchEvent. */
function dispatchObserved(target: HTMLElement, event: Event): { defaultPrevented: boolean; errors: string[] } {
  const errors: string[] = [];
  const onError = (error: ErrorEvent) => {
    errors.push(error.message);
  };
  window.addEventListener("error", onError);
  try {
    target.dispatchEvent(event);
  } finally {
    window.removeEventListener("error", onError);
  }
  return { defaultPrevented: event.defaultPrevented, errors };
}

function observedResponse(
  windowLabel: string,
  request: AnyUiAutomationRequest,
  target: HTMLElement,
  diagnostics: UiAutomationDiagnostics,
  errors: string[],
): AnyUiAutomationResponse {
  if (errors.length === 0) return successResponse(windowLabel, request, snapshotTarget(target), diagnostics);
  return errorResponse(windowLabel, request, "listener_exception", errors[0]!, availableTargets(), diagnostics); // length > 0
}

function topmostElementAtCenter(element: HTMLElement): { ok: true } | { ok: false; element: HTMLElement | null } {
  if (typeof document.elementFromPoint !== "function") {
    return { ok: true };
  }

  const { clientX, clientY } = elementCenterPoint(element);
  const top = document.elementFromPoint(clientX, clientY);
  if (!top) {
    return { ok: false, element: null };
  }

  if (isSameOrComposedDescendant(element, top)) {
    return { ok: true };
  }

  return { ok: false, element: top instanceof HTMLElement ? top : null };
}

function isSameOrComposedDescendant(parent: HTMLElement, child: Element): boolean {
  let current: Node | null = child;
  while (current) {
    if (current === parent) return true;
    if (current.parentNode) {
      current = current.parentNode;
      continue;
    }
    const root = current.getRootNode();
    current = root instanceof ShadowRoot ? root.host : null;
  }
  return false;
}

function targetRect(element: HTMLElement): UiAutomationTargetRect | null {
  const rect = element.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) return null;
  return {
    x: rect.x,
    y: rect.y,
    width: rect.width,
    height: rect.height,
  };
}

function baseDiagnostics(): UiAutomationDiagnostics {
  return {
    devicePixelRatio: window.devicePixelRatio || 1,
    viewport: {
      width: window.innerWidth,
      height: window.innerHeight,
    },
  };
}
