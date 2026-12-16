// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { __setTransportForTests } from "./ipc";
import {
  getProjectColor,
  onProjectColorUpdated,
  pendingProjectColor,
  projectColors,
  projectColorStyle,
  setProjectColor,
} from "./project-color";
import { FakeTransport } from "./testing/fake-transport";

describe("project colors", () => {
  it("uses the higher WCAG contrast for every allowed background", () => {
    expect(projectColors).toEqual({
      indigo: "#4338ca", blue: "#1d4ed8", teal: "#0f766e", green: "#15803d",
      amber: "#fbbf24", orange: "#f97316", rose: "#be123c", violet: "#7c3aed",
    });
    for (const [name, hex] of Object.entries(projectColors)) {
      const [red, green, blue] = [1, 3, 5].map((i) => {
        const value = Number("0x" + hex.slice(i, i + 2)) / 255;
        return value <= 0.04045 ? value / 12.92 : Math.pow((value + 0.055) / 1.055, 2.4);
      });
      const light = red * 0.2126 + green * 0.7152 + blue * 0.0722 + 0.05;
      const contrast = { "#000": light / 0.05, "#fff": 1.05 / light };
      const style = projectColorStyle(name)!;
      expect(style.background).toBe(hex);
      const chosen = contrast[style.color as keyof typeof contrast];
      expect(chosen).toBe(Math.max(...Object.values(contrast)));
      expect(chosen).toBeGreaterThanOrEqual(4.5);
    }
    for (const token of [null, "red", "#fff", "constructor", "__proto__", ["blue"]]) {
      expect(projectColorStyle(token)).toBeUndefined();
    }
  });

  it("uses literal IPC calls, validates replies and treats updates as invalidations", async () => {
    const fake = new FakeTransport();
    const restore = __setTransportForTests(fake);
    const path = "/a";
    try {
      fake.resolve("get_project_color", "blue");
      fake.onInvoke("set_project_color", ({ color }) => color);
      const changed = vi.fn();
      const stop = await onProjectColorUpdated(changed);
      expect(await getProjectColor(path)).toBe("blue");
      const save = setProjectColor(path, "teal");
      expect(pendingProjectColor(path)).toBe(save);
      expect(setProjectColor(path, "rose")).toBe(save);
      expect(await save).toBe("teal");
      expect(pendingProjectColor(path)).toBeUndefined();
      expect(await setProjectColor(path, null)).toBeNull();
      expect(fake.calls).toEqual([
        { cmd: "get_project_color", args: { path } },
        { cmd: "set_project_color", args: { path, color: "teal" } },
        { cmd: "set_project_color", args: { path, color: null } },
      ]);
      fake.resolve("get_project_color", "constructor");
      expect(await getProjectColor(path)).toBeNull();
      fake.emitFromBackend("project_color_updated", { projectPath: path, color: "rose" });
      stop();
      fake.emitFromBackend("project_color_updated", { projectPath: path, color: null });
      expect(changed.mock.calls).toEqual([[path]]);
    } finally {
      restore();
    }
  });
});
