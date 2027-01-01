import type { UiAutomationDiagnostics, UiAutomationTarget } from "./types";

export type ClientPoint = { clientX: number; clientY: number };

let hoveredElement: HTMLElement | null = null;
let hoveredChain: HTMLElement[] = [];

export function getHoveredElement(): HTMLElement | null {
  return hoveredElement;
}

export function resetHoverStateForTests(): void {
  hoveredElement = null;
  hoveredChain = [];
}

export function parentElementOrHost(element: HTMLElement): HTMLElement | null {
  if (element.parentElement) return element.parentElement;
  const root = element.getRootNode();
  if (root instanceof ShadowRoot && root.host instanceof HTMLElement) {
    return root.host;
  }
  return null;
}

export function elementCenterPoint(element: HTMLElement): { clientX: number; clientY: number } {
  const rect = element.getBoundingClientRect();
  return {
    clientX: rect.x + rect.width / 2,
    clientY: rect.y + rect.height / 2,
  };
}

export function createContextMenuEvent(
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

export function dispatchHoverEnter(to: HTMLElement): HoverDiagnostics {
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

export function dispatchHoverLeave(): HoverDiagnostics {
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

function firstCommonAncestor(fromChain: HTMLElement[], toChain: HTMLElement[]): HTMLElement | null {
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

export function emptyHoverTarget(): UiAutomationTarget {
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

export function newEventWithView<E extends Event, I extends EventInit>(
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

export type UiPointerOperation = {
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

const UI_KEY_CHORD = new RegExp(
  /^(Ctrl\+)?(Alt\+)?(Shift\+)?(Meta\+)?/.source +
    /(Escape|Enter|Space|Tab|ArrowUp|ArrowDown|ArrowLeft|ArrowRight|Home|End)$/.source,
);

export function parseUiPointerOperation(
  value: string | null | undefined,
): UiPointerOperation | null {
  if (typeof value !== "string" || !Object.hasOwn(UI_POINTER_OPERATIONS, value)) return null;
  return UI_POINTER_OPERATIONS[value] ?? null;
}

export function parseUiKeyChord(value: string | null | undefined): UiKeyChord | null {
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

export function pointerPoint(
  element: HTMLElement,
  position: UiPointerOperation["position"],
): ClientPoint {
  const center = elementCenterPoint(element);
  const rect = element.getBoundingClientRect();
  if (position === "top" && rect.height >= 3)
    return { clientX: center.clientX, clientY: rect.top + 1 };
  if (position === "bottom" && rect.height >= 3)
    return { clientX: center.clientX, clientY: rect.bottom - 1 };
  return center;
}

/** Every pointer event goes to the source (capture emulation). */
export function dispatchPointerEvent(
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

/** Dispatches while collecting listener exceptions, which the DOM reports as
 *  window "error" events instead of throwing out of dispatchEvent. */
export function dispatchObserved(
  target: HTMLElement,
  event: Event,
): { defaultPrevented: boolean; errors: string[] } {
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
