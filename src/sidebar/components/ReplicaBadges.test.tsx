// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createSignal, Show } from "solid-js";
import { render } from "solid-js/web";
import type { QuestionBoardChanged, QuestionBoardStatus } from "../../shared/question-board";
import QuestionBoardButton from "../../terminal/components/QuestionBoardButton";
import { idleTitle, projectKey, RoomQuestions } from "./ReplicaBadges";

const api = vi.hoisted(() => ({
  status: vi.fn(),
  open: vi.fn(),
  onChanged: vi.fn(),
  onArchive: vi.fn(),
  onConnected: vi.fn(),
}));
vi.mock("../../shared/question-board", () => ({ QuestionBoardAPI: api }));

const a = "/a/Foo/.ac/room-1-x";
const b = "/b/Foo/.ac/room-1-x";
const keyA = "439db738f9ae42e39c2a292e978450d0";
const keyB = "7256ab22723fcc4b94f04fe896fbfb9f";
const windows = "8736c8ca76dbf934402f218e33171445";
const unc = "7bead41c4035f2ec0b05e9ce8884a27b";
const room = (roomKey: string, count = 1, blocking = false) => ({ roomKey, count, blocking });
const link = { target: { project: "Foo", room: "room-1-x" }, testId: "questions" };
const OPENS = ". Open the question board";
const root = document.createElement("div");
const badge = () => root.querySelector<HTMLElement>(".room-question-count");
const onError = vi.fn();
const globalCount = () => root.querySelector(".question-board-button svg text");
const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));
const stopChanged = vi.fn();
const stopArchive = vi.fn();
let archive: () => void;
const stopConnected = vi.fn();
let emit: (s: QuestionBoardChanged) => void;
let dispose: (() => void) | undefined;

function status(openCount: number, hasBlocking: boolean, ...rooms: QuestionBoardStatus["rooms"]) {
  api.status.mockResolvedValue({ openCount, hasBlocking, rooms });
}

function mount(path: string) {
  dispose = render(() => <RoomQuestions path={path} coord={true} {...link} />, root);
}

beforeEach(() => {
  vi.clearAllMocks();
  api.onChanged.mockImplementation(async (cb: typeof emit) => {
    emit = cb;
    return stopChanged;
  });
  api.onConnected.mockResolvedValue(stopConnected);
  api.onArchive.mockImplementation(async (cb: () => void) => {
    archive = cb;
    return stopArchive;
  });
});

afterEach(() => {
  document.documentElement.classList.remove("light-theme");
  dispose?.();
  dispose = undefined;
});

describe("RoomQuestions", () => {
  it("shares one snapshot until the last coordinator leaves, even at equal totals", async () => {
    const [global, setGlobal] = createSignal(true);
    const [coord, setCoord] = createSignal(true);
    status(1, true, room(keyA, 1, true));
    dispose = render(() => (
      <>
        <Show when={global()}><QuestionBoardButton onError={onError} /></Show>
        <div id="a"><RoomQuestions path={a + "/__agent_a"} coord={coord()} {...link} /></div>
        <div id="b"><RoomQuestions path={b + "/__agent_b"} coord={coord()} {...link} /></div>
      </>
    ), root);
    await flush();
    expect(api.onChanged).toHaveBeenCalledOnce();
    expect(api.onConnected).toHaveBeenCalledOnce();
    expect(api.status).toHaveBeenCalledOnce();
    expect(globalCount()?.textContent).toBe("1");
    expect(root.querySelector("#a .blocking")?.textContent).toBe("1");
    expect(root.querySelector("#b button")).toBeNull();

    status(2, true, room(keyA, 1, true), room(keyB));
    emit({ openCount: 2 });
    await flush();
    expect(globalCount()?.textContent).toBe("2");
    expect(globalCount()?.closest(".has-blocking")).not.toBeNull();
    expect(root.querySelector("#a .blocking")?.textContent).toBe("1");
    expect(root.querySelector("#b .room-question-count")?.textContent).toBe("1");
    expect(root.querySelector("#b .blocking")).toBeNull();
    expect(root.querySelector("#b button")?.getAttribute("title")).toBe(
      "1 question in this room needs your answer" + OPENS,
    );

    status(2, false, room(keyA, 2));
    emit({ openCount: 2 });
    await flush();
    expect(api.status).toHaveBeenCalledTimes(3);
    expect(root.querySelector("#b button")).toBeNull();
    expect(badge()?.textContent).toBe("2");
    expect(badge()?.title).toBe("2 questions in this room need your answer" + OPENS);
    expect(badge()?.getAttribute("aria-label")).toBe(badge()?.title);
    expect(badge()?.classList.contains("blocking")).toBe(false);
    setGlobal(false);
    expect(globalCount()).toBeNull();
    status(1, true, room(keyB, 1, true));
    emit({ openCount: 1 });
    await flush();
    expect(root.querySelector("#b .blocking")?.textContent).toBe("1");
    expect(api.status).toHaveBeenCalledTimes(4);
    expect(api.onChanged).toHaveBeenCalledOnce();
    expect(api.onConnected).toHaveBeenCalledOnce();
    expect(api.onArchive).toHaveBeenCalledOnce();
    expect(stopArchive).not.toHaveBeenCalled();
    expect(stopChanged).not.toHaveBeenCalled();
    expect(stopConnected).not.toHaveBeenCalled();
    setCoord(false);
    expect(badge()).toBeNull();
    expect(stopArchive).toHaveBeenCalledOnce();
    expect(stopChanged).toHaveBeenCalledOnce();
    expect(stopConnected).toHaveBeenCalledOnce();
  });

  it.each(["dark", "light"])("uses one neutral hidden badge in %s mode", async (theme) => {
    document.documentElement.classList.toggle("light-theme", theme === "light");
    status(2, false, { ...room(keyA, 1, true), hidden: true }, room(keyB, 2));
    dispose = render(() => (
      <>
        <QuestionBoardButton onError={onError} />
        <RoomQuestions path={a + "/__agent_a"} coord={true} {...link} />
        <RoomQuestions path={a + "/__agent_b"} coord={false} {...link} />
      </>
    ), root);
    await flush();
    expect(root.querySelectorAll(".room-question-count")).toHaveLength(1);
    expect(badge()?.classList.contains("room-hidden-count")).toBe(true);
    expect(badge()?.classList.contains("blocking")).toBe(false);
    expect(badge()?.title).toBe("1 question in this room needs your answer (hidden)" + OPENS);
    expect(badge()?.getAttribute("aria-label")).toBe(badge()?.title);
    expect(globalCount()?.textContent).toBe("2");
    expect(globalCount()?.closest(".has-blocking")).toBeNull();

    status(2, false, { ...room(keyA, 2), hidden: true }, room(keyB, 2));
    emit({ openCount: 5 });
    await flush();
    expect(badge()?.textContent).toBe("2");
    expect(globalCount()?.textContent).toBe("2");

    status(3, true, room(keyA, 1, true), room(keyB, 2));
    emit({ openCount: 3 });
    await flush();
    expect(globalCount()?.textContent).toBe("3");
    expect(globalCount()?.closest(".has-blocking")).not.toBeNull();
    expect(badge()?.classList.contains("room-hidden-count")).toBe(false);
    expect(badge()?.classList.contains("blocking")).toBe(true);
    expect(badge()?.title).toContain("(blocking)");

    status(2, false, { ...room(keyA, 0), hidden: true }, room(keyB, 2));
    emit({ openCount: 3 });
    await flush();
    expect(badge()).toBeNull();
  });

  it("tracks path and coordinator changes without matching a different project", async () => {
    const [path, setPath] = createSignal(a + "/__agent_a");
    const [coord, setCoord] = createSignal(false);
    status(1, true, room(keyA, 1, true));
    dispose = render(() => <RoomQuestions path={path()} coord={coord()} {...link} />, root);
    await flush();
    expect(api.onChanged).not.toHaveBeenCalled();
    expect(api.onConnected).not.toHaveBeenCalled();
    expect(api.status).not.toHaveBeenCalled();
    setCoord(true);
    await flush();
    expect(badge()?.textContent).toBe("1");
    setPath(b + "/__agent_a");
    expect(badge()).toBeNull();
    setPath(a + "/__agent_b");
    expect(badge()?.classList.contains("blocking")).toBe(true);
    expect(api.status).toHaveBeenCalledOnce();
  });

  it("shows the blocking Windows Team count with the exact accessible label", async () => {
    status(1, true, room("db3c7af2e448c3da9cd6bb0da3917498", 1, true));
    mount("C:/Foo/.ac/room-1-Team/__agent_bob");
    await flush();
    expect(badge()?.tagName).toBe("BUTTON");
    expect(badge()?.classList.contains("question-board-count")).toBe(true);
    expect(badge()?.classList.contains("blocking")).toBe(true);
    expect(badge()?.textContent).toBe("1");
    expect(badge()?.title).toBe("1 question in this room needs your answer (blocking)" + OPENS);
    expect(badge()?.getAttribute("aria-label")).toBe(badge()?.title);
  });

  it("leaves a Unix room mismatch in the global count only", async () => {
    status(1, false);
    dispose = render(() => (
      <>
        <QuestionBoardButton onError={onError} />
        <RoomQuestions path="/Foo/.ac/room-1-Team/__agent_bob" coord={true} {...link} />
      </>
    ), root);
    await flush();
    expect(globalCount()?.textContent).toBe("1");
    expect(badge()).toBeNull();
  });

  it("hides archived rooms and restores their blocking badge with the total", async () => {
    status(1, true, room(keyA, 1, true));
    dispose = render(() => (
      <>
        <QuestionBoardButton onError={onError} />
        <RoomQuestions path={a + "/__agent_a"} coord={true} {...link} />
      </>
    ), root);
    await flush();
    expect(badge()?.classList.contains("blocking")).toBe(true);
    let finish!: (value: QuestionBoardStatus) => void;
    api.status.mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }));
    emit({ openCount: 9 });
    status(0, false);
    archive();
    expect(badge()?.textContent).toBe("1");
    finish({ openCount: 9, rooms: [room(keyA, 9)] });
    await flush();
    expect(badge()).toBeNull();
    expect(globalCount()?.textContent).toBe("?");
    status(1, true, room(keyA, 1, true));
    archive();
    await flush();
    expect(globalCount()?.textContent).toBe("1");
    expect(badge()?.classList.contains("blocking")).toBe(true);
    expect(api.onArchive).toHaveBeenCalledOnce();
  });

  it("opens the board on its project and room, also when the room is hidden", async () => {
    document.body.append(root);
    try {
      status(0, false, { ...room(keyA), hidden: true });
      mount(a + "/__agent_a");
      await flush();
      expect(badge()?.dataset.acTestid).toBe("questions");
      badge()!.click();
      expect(api.open.mock.calls).toEqual([[link.target]]);

      status(1, false, room(keyA));
      emit({ openCount: 1 });
      await flush();
      expect(badge()?.classList.contains("room-hidden-count")).toBe(false);
      badge()!.click();
      expect(api.open.mock.calls).toEqual([[link.target], [link.target]]);
    } finally {
      root.remove();
    }
  });

  it("hides a zero count", async () => {
    status(0, false, room(keyA, 0));
    mount(a + "/__agent_a");
    await flush();
    expect(badge()).toBeNull();
  });

  it.each([
    [a, keyA],
    [b, keyB],
    ["C:\\ñ/.ac\\\\room-1-x", windows],
    ["\\\\?\\C:\\ñ/.AC/ROOM-1-X", windows],
    ["\\\\Server\\Share\\Foo\\.ac\\r", unc],
    ["//?/UNC/server/share/foo/.ac/R", unc],
    ["/a\\b/.ac/r", "6c063c632e34dfd770c2afc3ad3796bf"],
  ])("matches both agent paths under %s", async (parent, key) => {
    const [agent, setAgent] = createSignal("a");
    status(12, true, room(key, 12, true));
    dispose = render(() => (
      <RoomQuestions path={parent + "/__agent_" + agent() + "//"} coord={true} {...link} />
    ), root);
    await flush();
    expect(badge()?.textContent).toBe("12");
    setAgent("b");
    expect(badge()?.title).toBe("12 questions in this room need your answer (blocking)" + OPENS);
    expect(badge()?.getAttribute("aria-label")).toBe(badge()?.title);
  });

  it.each([
    "/a/foo/.ac/room-1-x/__agent_a",
    "a/Foo/.ac/room-1-x/__agent_a",
    a + "/__agent_",
    a + "/_agent_a",
    "/.ac/r/__agent_a",
    "C:/Ñ/.ac/room-1-x/__agent_a",
  ])("rejects a different or invalid parent or replica in %s", async (path) => {
    status(3, false, room(keyA), room(windows), room("f8aff852713c64bf6e0fe632f367b3ed"));
    mount(path);
    await flush();
    expect(badge()).toBeNull();
  });
});

it("projectKey matches the hashes of question_board/store.rs path_key", () => {
  expect(projectKey(a)).toBe(keyA);
  expect(projectKey(a + "/")).toBe(keyA);
  expect(projectKey("C:\\ñ/.ac\\\\room-1-x")).toBe(windows);
  expect(projectKey("\\\\?\\C:\\ñ/.AC/ROOM-1-X\\")).toBe(windows);
  expect(projectKey("\\\\Server\\Share\\Foo\\.ac\\r")).toBe(unc);
  expect(projectKey("//?/UNC/server/share/foo/.ac/R")).toBe(unc);
  expect(projectKey("a/Foo/.ac/room-1-x")).toBeUndefined();
});

it("preserves the idle title with and without auto-close", () => {
  const base = "Time this team has been idle. Resets when you message the orchestrator or " +
    "any member is active (persists across restarts).";
  expect(idleTitle(false)).toBe(base);
  expect(idleTitle(true)).toBe(base + " The team auto-closes at the configured limit.");
});
