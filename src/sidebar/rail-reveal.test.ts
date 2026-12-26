// @vitest-environment jsdom
import { createRoot, createSignal } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { MainSidebarSide } from "../shared/types";
import { createRailReveal } from "./rail-reveal";

// The body of the sidebar spans x 700-1000 and y 100-800; the strip is 6 px and the rail 68.
const BODY = { left: 700, right: 1000, top: 100, bottom: 800 } as DOMRect;
const disposers: (() => void)[] = [];

function sized(tag: string, width: number): HTMLElement {
  const element = document.createElement(tag);
  Object.defineProperty(element, "offsetWidth", { value: width });
  return element;
}

function setup(initialSide: MainSidebarSide = "right") {
  const [side, setSide] = createSignal(initialSide);
  const [active, setActive] = createSignal(true);
  const [held, setHeld] = createSignal(false);
  const [reads, setReads] = createSignal(0);
  const parts = { body: sized("div", 300), strip: sized("button", 6), rail: sized("aside", 68) };
  parts.body.getBoundingClientRect = () => BODY;
  parts.body.append(parts.strip, parts.rail);
  document.body.append(parts.body);
  const { reveal, dispose } = createRoot((disposeRoot) => ({
    dispose: disposeRoot,
    reveal: createRailReveal({
      // Both depend on settings that are read again without having changed.
      side: () => (reads(), side()),
      active: () => (reads(), active()),
      held,
      parts: () => parts,
    }),
  }));
  disposers.push(dispose);
  const readAgain = () => { setReads((count) => count + 1); };
  return { ...parts, ...reveal, dispose, setSide, setActive, setHeld, readAgain };
}

const pointer = (type: string, x: number, y: number, pointerType = "mouse") =>
  // jsdom has no PointerEvent.
  Object.assign(new MouseEvent(type, { bubbles: true, clientX: x, clientY: y }), { pointerType });
const moveTo = (x: number, y = 400, pointerType = "mouse") =>
  document.body.dispatchEvent(pointer("pointermove", x, y, pointerType));
const leaveWindow = (pointerType = "mouse") =>
  document.documentElement.dispatchEvent(
    Object.assign(new MouseEvent("pointerleave"), { pointerType }),
  );
const wait = (ms: number) => vi.advanceTimersByTime(ms);

beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => {
  disposers.splice(0).forEach((dispose) => dispose());
  document.body.replaceChildren();
  vi.useRealTimers();
});

describe("the mouse and the hidden rail", () => {
  it("shows it after 150 ms in the zone, not after 149", () => {
    const { out } = setup();
    moveTo(997);
    wait(149);
    expect(out()).toBe(false);
    wait(1);
    expect(out()).toBe(true);
  });

  it("counts from the entry, not from the last move", () => {
    const { out } = setup();
    moveTo(997);
    wait(100);
    moveTo(996);
    wait(50);
    expect(out()).toBe(true);
  });

  it("does not show it when the mouse only passes by", () => {
    const { out } = setup();
    moveTo(997);
    wait(149);
    moveTo(900);
    wait(1000);
    expect(out()).toBe(false);
  });

  it("does not follow a finger, neither to show it nor when it is lifted", () => {
    const { out, onStripClick } = setup();
    moveTo(997, 400, "touch");
    wait(1000);
    expect(out()).toBe(false);
    onStripClick(new MouseEvent("click", { detail: 1 }));
    leaveWindow("touch");
    wait(1000);
    expect(out()).toBe(true);
  });
});

describe("the mouse and the rail that is out", () => {
  const shown = (side?: MainSidebarSide) => {
    const reveal = setup(side);
    moveTo(side === "left" ? 703 : 997);
    wait(150);
    expect(reveal.out()).toBe(true);
    return reveal;
  };

  it("hides it after 300 ms away, not after 299", () => {
    const { out } = shown();
    moveTo(900);
    wait(299);
    expect(out()).toBe(true);
    wait(1);
    expect(out()).toBe(false);
  });

  it("forgets the wait when the mouse comes back after 200 ms", () => {
    const { out } = shown();
    moveTo(900);
    wait(200);
    moveTo(940);
    wait(1000);
    expect(out()).toBe(true);
    moveTo(900);
    wait(299);
    expect(out()).toBe(true);
  });

  it("hides it 300 ms after the mouse leaves the window", () => {
    const { out } = shown();
    leaveWindow();
    wait(299);
    expect(out()).toBe(true);
    wait(1);
    expect(out()).toBe(false);
  });

  it("waits for what holds it, and only then applies the rule of the mouse", () => {
    const { out, setHeld } = shown();
    setHeld(true);
    moveTo(900);
    wait(5000);
    expect(out()).toBe(true);
    setHeld(false);
    wait(299);
    expect(out()).toBe(true);
    wait(1);
    expect(out()).toBe(false);
  });

  it("drops a wait that was running when something starts to hold it", () => {
    const { out, setHeld } = shown();
    moveTo(900);
    wait(200);
    setHeld(true);
    wait(5000);
    expect(out()).toBe(true);
  });

  it("stays out after the hold when the mouse is on it or was not used", () => {
    const { out, setHeld, onStripClick } = shown();
    setHeld(true);
    setHeld(false);
    wait(5000);
    expect(out()).toBe(true);
    moveTo(900);
    onStripClick(new MouseEvent("click", { detail: 0 }));
    setHeld(true);
    setHeld(false);
    wait(5000);
    expect(out()).toBe(true);
  });

  // [side, x, in the strip's zone, in the rail's zone]
  it.each([
    ["right", 993, false, true], ["right", 994, true, true], ["right", 1040, true, true],
    ["right", 1041, false, false], ["right", 932, false, true], ["right", 931, false, false],
    ["right", 703, false, false],
    ["left", 707, false, true], ["left", 706, true, true], ["left", 660, true, true],
    ["left", 659, false, false], ["left", 768, false, true], ["left", 769, false, false],
    ["left", 997, false, false],
  ] as const)("on the %s, x %i", (side, x, showsIt, keepsIt) => {
    const hidden = setup(side);
    moveTo(x);
    wait(1000);
    expect(hidden.out()).toBe(showsIt);
    hidden.dispose();
    const { out } = shown(side);
    moveTo(x);
    wait(1000);
    expect(out()).toBe(keepsIt);
  });

  it.each([[99, false], [100, true], [800, true], [801, false]])(
    "is as tall as the body of the sidebar: y %i", (y, near) => {
      const { out } = setup();
      moveTo(997, y);
      wait(1000);
      expect(out()).toBe(near);
    },
  );
});

describe("turning it off", () => {
  it.each(["show", "hide"])("leaves no wait to %s after it unmounts", (pending) => {
    const { dispose, out } = setup();
    moveTo(997);
    if (pending === "hide") {
      wait(150);
      moveTo(900);
    }
    expect(vi.getTimerCount()).toBe(1);
    dispose();
    expect(vi.getTimerCount()).toBe(0);
    moveTo(997);
    leaveWindow();
    expect(vi.getTimerCount()).toBe(0);
    expect(out()).toBe(false);
  });

  it("stops while it is not active, and starts hidden again", () => {
    const { out, setActive } = setup();
    moveTo(997);
    wait(150);
    setActive(false);
    expect(out()).toBe(false);
    moveTo(997);
    wait(1000);
    expect(out()).toBe(false);
    setActive(true);
    expect(out()).toBe(false);
    moveTo(997);
    wait(150);
    expect(out()).toBe(true);
  });

  it("starts out when something in the rail is in use", () => {
    const { out, setActive, setHeld } = setup();
    setActive(false);
    setHeld(true);
    setActive(true);
    expect(out()).toBe(true);
  });

  it("ignores settings that were read again without a change", () => {
    const { out, readAgain } = setup();
    moveTo(997);
    wait(150);
    readAgain();
    expect(out()).toBe(true);
  });

  it("hides when the rail changes sides", () => {
    const { out, setSide } = setup();
    moveTo(997);
    wait(150);
    setSide("left");
    expect(out()).toBe(false);
  });
});
