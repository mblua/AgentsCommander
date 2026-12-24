// #5336: green and yellow toast text must reach WCAG AA 4.5:1 in both themes.
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const ROOT = new URL("../../../", import.meta.url);
const CASES: [file: string, selector: string][] = [
  ["src/shared/styles/toast.css", ".toast-item--success"],
  ["src/shared/styles/toast.css", ".toast-item--warning"],
  ["src/sidebar/styles/sidebar.css", ".toast-success"],
  ["src/sidebar/styles/sidebar.css", ".toast-warning"],
];

const read = (path: string) => readFileSync(new URL(path, ROOT), "utf8");
const strip = (text: string) => text.replace(/\/\*[\s\S]*?\*\//g, "");
const esc = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** Declarations that win for `selector`: every rule whose selector list names it, in order. */
function lastBody(css: string, selector: string): string | null {
  const won = new Map<string, string>();
  for (const m of css.matchAll(/([^{}]*)\{([^{}]*)\}/g)) {
    if (!(m[1] ?? "").split(",").some((part) => part.trim() === selector)) continue;
    for (const decl of (m[2] ?? "").split(";")) {
      const k = decl.indexOf(":");
      if (k > 0) won.set(decl.slice(0, k).trim(), decl.slice(k + 1).trim());
    }
  }
  if (won.size === 0) return null;
  return [...won].map(([p, v]) => `${p}: ${v};`).join(" ");
}

function hex(body: string, prop: string): [number, number, number] {
  const m = new RegExp(`(?:^|[;\\s])${prop}\\s*:\\s*#([0-9a-fA-F]{3}|[0-9a-fA-F]{6})\\s*;`).exec(
    body,
  );
  if (!m) throw new Error(`${prop} is not an opaque hex color`);
  const h = m[1]!.length === 3 ? [...m[1]!].map((c) => c + c).join("") : m[1]!;
  return [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16)) as [number, number, number];
}

function luminance([r, g, b]: [number, number, number]): number {
  const lin = (c: number) => {
    const s = c / 255;
    return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
}

function ratio(a: [number, number, number], b: [number, number, number]): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x) as [number, number];
  return (hi + 0.05) / (lo + 0.05);
}

describe("#5336 toast contrast", () => {
  for (const [file, selector] of CASES) {
    it(`${selector} in ${file} reaches 4.5:1 in both themes`, () => {
      const css = strip(read(file));
      const body = lastBody(css, selector);
      expect(body, `no standalone ${selector} rule`).not.toBeNull();
      expect(ratio(hex(body!, "background"), hex(body!, "color"))).toBeGreaterThanOrEqual(4.5);
      const light = new RegExp(`html\\.light-theme[^{}]*${esc(selector)}(?![\\w-])[^{}]*\\{`);
      expect(light.test(css)).toBe(false);
    });
  }
});
