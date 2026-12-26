// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { FakeTransport } from "../shared/testing/fake-transport";
import { __setTransportForTests } from "../shared/ipc";
import { toastStore, TOAST_EXIT_MS } from "../shared/stores/toasts";
import type { PacmanSkip } from "../shared/types";
import {
  agentUpdateStore, resetAgentUpdateForTests, wireAgentUpdateListeners,
} from "./agent-update";

let fake: FakeTransport;
let restore: () => void;
const codex = { command: "codex", label: "Codex", saved: true };
const other = { command: "opencode", label: "OpenCode", saved: false };
const saved = "Auto-update turned off for Codex (codex) because pacman manages it. " +
  "Update Codex with your system (sudo pacman -Syu).";
const failed = "Auto-update skipped for OpenCode (opencode) because pacman manages it. " +
  "Could not save the setting. Update OpenCode with your system (sudo pacman -Syu).";
const tag = "agent-update-pacman";
const warning = () => toastStore.items.find((item) => item.tag === tag);
const finish = (pacmanSkips?: PacmanSkip[]) =>
  fake.emitFromBackend("agent_updates_finished", { results: [], pacmanSkips });
const snapshot = (pacmanSkips?: PacmanSkip[], inProgress = false) => ({
  results: [], prompt: null, running: [], verifying: [], cancelRequested: [],
  cancelAllRequested: false, inProgress, pacmanSkips,
});

beforeEach(() => {
  fake = new FakeTransport();
  restore = __setTransportForTests(fake);
  vi.useFakeTimers();
});

afterEach(() => {
  toastStore.clear();
  resetAgentUpdateForTests();
  vi.useRealTimers();
  restore();
});

it.each([true, false])("deduplicates across mounts, event first %s", async (first) => {
  let deliver!: (value: ReturnType<typeof snapshot>) => void;
  const pending = new Promise<ReturnType<typeof snapshot>>((resolve) => { deliver = resolve; });
  fake.resolve("get_agent_update_status", pending);
  const off = await wireAgentUpdateListeners();
  if (first) finish([codex]);
  deliver(snapshot([codex], !first));
  await vi.advanceTimersByTimeAsync(0);
  expect(warning()?.message).toBe(saved);
  finish([codex, other]);
  await vi.advanceTimersByTimeAsync(60000);
  expect(toastStore.items).toHaveLength(1);
  expect(warning()).toMatchObject({
    pinned: true, kind: "warning", exiting: false, message: [saved, failed].join("\n"),
  });
  expect(agentUpdateStore[0].summary).not.toBe("shown");
  off.forEach((stop) => stop());
  toastStore.dismissByTag(tag);
  await vi.advanceTimersByTimeAsync(TOAST_EXIT_MS + 1);
  fake.resolve("get_agent_update_status", snapshot([codex, other]));
  await wireAgentUpdateListeners();
  await vi.advanceTimersByTimeAsync(0);
  expect(warning()).toBeUndefined();
});

it("keeps five reasons together under pressure and drops closed text during exit", async () => {
  const rows = ["a", "b", "c", "d", "e"].map((command) => ({ ...codex, command }));
  fake.resolve("get_agent_update_status", snapshot(rows));
  toastStore.info("menu", { pinned: true, durationMs: null });
  await wireAgentUpdateListeners();
  await vi.advanceTimersByTimeAsync(0);
  for (let i = 0; i < 10; i++) toastStore.error(String(i));
  expect(toastStore.items).toHaveLength(4);
  expect(toastStore.items.some((item) => item.message === "menu")).toBe(true);
  expect(warning()?.message).toBe(
    rows.map(({ command }) => saved.replace("(codex)", "(" + command + ")")).join("\n"),
  );
  toastStore.dismissByTag(tag);
  finish([...rows, other]);
  await vi.advanceTimersByTimeAsync(TOAST_EXIT_MS + 1);
  expect(warning()?.message).toBe(failed);
});

it("accepts old payloads and keeps unrelated failures red", async () => {
  fake.resolve("get_agent_update_status", snapshot());
  await wireAgentUpdateListeners();
  finish();
  expect(warning()).toBeUndefined();
  fake.emitFromBackend("agent_updates_finished", {
    results: [{ command: "npm", label: "Npm", ok: false, error: "exit 1" }],
    pacmanSkips: [other],
  });
  expect(warning()?.message).toBe(failed);
  expect(toastStore.items.some((item) => item.kind === "error")).toBe(true);
});
