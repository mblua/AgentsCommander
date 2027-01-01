import { createSignal } from "solid-js";
import { getTransportConnectionState, onTransportConnectionState, transport } from "./ipc";

export const projectColors = {
  indigo: "#4338ca",
  blue: "#1d4ed8",
  teal: "#0f766e",
  green: "#15803d",
  amber: "#fbbf24",
  orange: "#f97316",
  rose: "#be123c",
  violet: "#7c3aed",
} as const;

type FactoryColor = keyof typeof projectColors;
type HexColor = `#${string}`;
export type ProjectColor = FactoryColor | HexColor;
type Color = ProjectColor | null;

const factoryNames = new Map<string, FactoryColor>(
  (Object.keys(projectColors) as FactoryColor[]).map((name) => [projectColors[name], name]),
);

export function validHex(value: string): value is HexColor {
  return /^#[0-9a-fA-F]{6}$/.test(value);
}

export function validColor(value: unknown): Color {
  if (typeof value !== "string") return null;
  if (Object.hasOwn(projectColors, value)) return value as FactoryColor;
  if (!validHex(value)) return null;
  const hex = value.toLowerCase() as HexColor;
  return factoryNames.get(hex) ?? hex;
}

function linear(channel: number) {
  const s = channel / 255;
  return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
}

export function projectColorStyle(value: unknown) {
  const token = validColor(value);
  if (!token) return undefined;
  const background = validHex(token) ? token : projectColors[token];
  const rgb = Number.parseInt(background.slice(1), 16);
  const luminance = 0.2126 * linear(rgb >> 16)
    + 0.7152 * linear((rgb >> 8) & 255)
    + 0.0722 * linear(rgb & 255);
  const black = (luminance + 0.05) / 0.05;
  const white = 1.05 / (luminance + 0.05);
  return { background, color: black > white ? "#000" : "#fff" };
}

// Discovery can replace a row while its save is in flight.
const [saves, setSaves] = createSignal(new Map<string, Promise<Color>>());

export function pendingProjectColor(path: string) {
  return saves().get(path);
}

export function pendingProjectColorCount() {
  return saves().size;
}

export async function getProjectColor(path: string): Promise<Color> {
  return validColor(await transport.invoke("get_project_color", { path }));
}

export function setProjectColor(path: string, color: Color): Promise<Color> {
  const pending = pendingProjectColor(path);
  if (pending) return pending;
  const save = Promise.resolve()
    .then(() => transport.invoke("set_project_color", { path, color }))
    .then(validColor)
    .finally(() => {
      if (pendingProjectColor(path) !== save) return;
      const next = new Map(saves());
      next.delete(path);
      setSaves(next);
    });
  setSaves(new Map(saves()).set(path, save));
  return save;
}

export async function onProjectColorUpdated(invalidate: (path: string) => void) {
  return transport.listen<{ projectPath: string; color: Color }>(
    "project_color_updated",
    (event) => {
      if (typeof event?.projectPath === "string") invalidate(event.projectPath);
    },
  );
}

export async function onProjectColorReconnect(refresh: () => void) {
  return onTransportConnectionState(({ state }) => {
    if (state === "connected") refresh();
  });
}

export interface ProjectColorPalette {
  colors: { color: ProjectColor; count: number }[];
  complete: boolean;
}

function paletteSnapshot(value: unknown): ProjectColorPalette {
  const invalid = "Invalid project color palette";
  if (!value || typeof value !== "object" || !("complete" in value)
    || typeof value.complete !== "boolean" || !("colors" in value)
    || !Array.isArray(value.colors)) throw new Error(invalid);

  const seen = new Set<ProjectColor>();
  const colors = value.colors.map((entry: unknown) => {
    if (!entry || typeof entry !== "object" || !("color" in entry) || !("count" in entry)) {
      throw new Error(invalid);
    }
    const color = validColor(entry.color);
    const count = entry.count;
    if (!color || seen.has(color) || typeof count !== "number"
      || !Number.isSafeInteger(count) || count < 0) throw new Error(invalid);
    seen.add(color);
    return { color, count };
  });
  return { colors, complete: value.complete };
}

export async function getProjectColorPalette() {
  if (getTransportConnectionState().state !== "connected") throw new Error("Disconnected");
  return paletteSnapshot(await transport.invoke("get_project_color_palette", {}));
}

export async function editProjectColorPalette(action: "add" | "remove", color: ProjectColor) {
  return paletteSnapshot(await transport.invoke("edit_project_color_palette", { action, color }));
}

export function listenProjectColorPalette(invalidate: () => void) {
  return [
    onProjectColorUpdated(invalidate),
    transport.listen("project_color_palette_updated", invalidate),
    transport.listen("project_registry_changed", invalidate),
    transport.listen("project_archive_changed", invalidate),
    onTransportConnectionState(invalidate),
  ];
}
