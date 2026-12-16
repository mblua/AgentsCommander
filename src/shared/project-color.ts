import { createSignal } from "solid-js";
import { onTransportConnectionState, transport } from "./ipc";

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

export type ProjectColor = keyof typeof projectColors;
type Color = ProjectColor | null;

function validColor(value: unknown): Color {
  return typeof value === "string" && Object.hasOwn(projectColors, value)
    ? value as ProjectColor
    : null;
}

function linear(channel: number) {
  const s = channel / 255;
  return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
}

export function projectColorStyle(value: unknown) {
  const token = validColor(value);
  if (!token) return undefined;
  const background = projectColors[token];
  const rgb = parseInt(background.slice(1), 16);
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
