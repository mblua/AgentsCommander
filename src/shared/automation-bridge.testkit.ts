import type { UiAutomationAction, UiAutomationRequest } from "./types";

export function request<A extends UiAutomationAction>(
  action: A,
  selector: string,
  value?: string,
  expiresAtUnixMs?: number | null,
): UiAutomationRequest<A> {
  return {
    requestId: `request-${action}-${selector}`,
    token: "token",
    window: "main",
    action,
    selector,
    value,
    expiresAtUnixMs,
  };
}

export function domRect(x = 10, y = 20, width = 120, height = 30): DOMRect {
  return {
    x,
    y,
    width,
    height,
    top: y,
    right: x + width,
    bottom: y + height,
    left: x,
    toJSON: () => ({}),
  } as DOMRect;
}

function domRectList(rect: DOMRect): DOMRectList {
  const list = [rect] as unknown as DOMRectList;
  Object.defineProperty(list, "item", {
    configurable: true,
    value: (index: number) => list[index] ?? null,
  });
  return list;
}

export function makeVisible<T extends HTMLElement>(element: T, rect = domRect()): T {
  Object.defineProperty(element, "getBoundingClientRect", {
    configurable: true,
    value: () => rect,
  });
  Object.defineProperty(element, "getClientRects", {
    configurable: true,
    value: () => domRectList(rect),
  });
  return element;
}

export function addTarget<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  testId: string,
  text?: string,
): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  makeVisible(element);
  element.setAttribute("data-ac-testid", testId);
  if (text) element.textContent = text;
  document.body.append(element);
  return element;
}

export const listenerCleanups: Array<() => void> = [];
