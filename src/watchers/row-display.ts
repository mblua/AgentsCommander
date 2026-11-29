/** A stable hue per watcher id, so the same watcher keeps its colour across openings. */
export function watcherHue(watcherId: string): number {
  let hash = 0;
  for (let i = 0; i < watcherId.length; i += 1) {
    hash = (hash * 31 + watcherId.charCodeAt(i)) % 360;
  }
  return hash;
}

export function modeTitle(mode: string): string {
  return mode === "state"
    ? "State: records when the condition was first seen, not that it still holds"
    : "Occurrence: one event per match";
}
