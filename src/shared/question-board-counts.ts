import { createSignal, onCleanup, onMount } from "solid-js";
import { QuestionBoardAPI, type QuestionBoardStatus } from "./question-board";

type Room = QuestionBoardStatus["rooms"][number];
type Project = NonNullable<QuestionBoardStatus["projects"]>[number];
type Counts = {
  openCount: number;
  hasBlocking: boolean;
  rooms: ReadonlyMap<string, Room>;
  projects: ReadonlyMap<string, Project>;
};
const empty: Counts = {
  openCount: 0,
  hasBlocking: false,
  rooms: new Map<string, Room>(),
  projects: new Map<string, Project>(),
};
const [counts, setCounts] = createSignal(empty);
let consumers = 0;
let stop: (() => void) | undefined;

// Each first mount owns a separate lifetime, including any outstanding promises.
function start() {
  let disposed = false;
  let busy = true;
  let pending = false;
  const unlistens: Array<() => void> = [];

  async function refresh() {
    if (disposed) return;
    if (busy) {
      pending = true;
      return;
    }
    busy = true;
    do {
      pending = false;
      try {
        const { openCount, hasBlocking, rooms, projects = [] } = await QuestionBoardAPI.status();
        if (disposed || pending) continue;
        if (!Array.isArray(rooms)) throw new Error("Missing room counts");
        setCounts({
          openCount,
          hasBlocking: hasBlocking === true,
          rooms: new Map(rooms.map((room) => [room.roomKey, room])),
          projects: new Map(projects.map((project) => [project.projectKey, project])),
        });
      } catch (error) {
        if (!disposed) console.warn("[question-board] status failed:", error);
      }
    } while (pending && !disposed);
    busy = false;
  }

  async function subscribe(listen: (cb: () => void) => Promise<() => void>) {
    try {
      const unlisten = await listen(refresh);
      if (disposed) unlisten();
      else unlistens.push(unlisten);
    } catch (error) {
      if (!disposed) console.warn("[question-board] listen failed:", error);
    }
  }

  void Promise.all([
    subscribe(QuestionBoardAPI.onChanged),
    subscribe(QuestionBoardAPI.onConnected),
    subscribe(QuestionBoardAPI.onArchive),
  ]).then(() => {
    busy = false;
    void refresh();
  });

  return () => {
    disposed = true;
    for (const unlisten of unlistens) unlisten();
    setCounts(empty);
  };
}

export function useQuestionBoardCounts() {
  onMount(() => {
    if (++consumers === 1) stop = start();
    onCleanup(() => {
      if (--consumers === 0) {
        stop?.();
        stop = undefined;
      }
    });
  });
  return counts;
}
