// The notices of the mouse near the sides of the main window.
// Mirrors `src-tauri/src/commands/window/main_window_edge.rs`, which only exists on Linux.
import { transport } from "./ipc";
import type { UnlistenFn } from "./transport";

/** Fractions of the width and the height of the page; a drag can go below 0 or above 1. */
export interface WindowEdgePoint {
  x: number;
  y: number;
  /** Near a side. False only once, when the mouse comes back to the middle. */
  edge: boolean;
}

/** `null`: the mouse left the window. */
export const onMainWindowEdge = async (
  callback: (point: WindowEdgePoint | null) => void,
): Promise<UnlistenFn> =>
  transport.listen<WindowEdgePoint | null>("main_window_edge", callback);
