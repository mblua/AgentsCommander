import { createEffect, onCleanup } from "solid-js";
import { NonStopAPI, onNonStopAlarm } from "../../shared/ipc";
import { playNonStopAlarm, stopNonStopAlarm, stopAllNonStopAlarms } from "../../shared/sound";
import type { UnlistenFn } from "../../shared/transport";
import type { NonStopReport } from "../../shared/types";
import {
  workgroupGroupsStore,
  nonStopDisplayName,
  nonStopMatchesWorkgroup
} from "../stores/workgroup-groups";
import { splitRoomsByActive } from "../components/room-session";
import { projectStore } from "../stores/project";
import { tempRoomsStore } from "../stores/temp-rooms";


const KEEPALIVE_MS = 10_000;

export function buildSnapshot(): NonStopReport[] {
  void tempRoomsStore.ensureLoaded();
  const reports: NonStopReport[] = [];
  for (const project of [...projectStore.projects, ...tempRoomsStore.railProjects()]) {
    void workgroupGroupsStore.ensureLoaded(project.path);
    const ns = workgroupGroupsStore.config(project.path).nonStop;
    if (!ns?.show) continue;
    const measuresOn = ns.telegram.enabled || ns.sound.enabled;
    if (!measuresOn)
      continue; // nothing to fire, do not report (show-on-zero-measures is silent by design)
    const members = project.workgroups.filter((wg) => nonStopMatchesWorkgroup(ns, wg));
    const total = members.length;
    if (total === 0) continue; // empty group, no disparity possible
    // A room whose repo is running CI is working: alerting about it would
    // be a false alarm. `NonStopReport`'s field names and the Rust consumer are
    // unchanged.
    const { active, notActive } = splitRoomsByActive(project.path, members);
    const working = active.length;
    reports.push({
      projectPath: project.path,
      groupName: nonStopDisplayName(ns.name),
      disparity: working < total,
      working,
      total,
      notWorkingWorkgroups: notActive.map((wg) => wg.name),
      toleranceSeconds: ns.toleranceSeconds,
      telegramEnabled: ns.telegram.enabled,
      telegramBotId: ns.telegram.botId ?? null,
      soundEnabled: ns.sound.enabled,
      soundSeconds: ns.sound.seconds,
    });
  }
  return reports;
}

export function startNonStopWatchdogClient(): void {
  let lastJson = "";
  const push = () => {
    const snapshot = buildSnapshot();
    const json = JSON.stringify(snapshot);
    if (json === lastJson) return; // dedupe unchanged snapshots
    lastJson = json;
    void NonStopAPI.report(snapshot).catch(() => {});
  };
  createEffect(push);
  const timer = setInterval(() => {
    lastJson = ""; // force a resend even if unchanged
    push();
  }, KEEPALIVE_MS);

  let unlisten: UnlistenFn | null = null;
  let disposed = false;
  void onNonStopAlarm((e) => {
    if (e.action === "start") {
      playNonStopAlarm(e.projectPath, e.seconds);
    } else {
      stopNonStopAlarm(e.projectPath);
    }
  })
    .then((fn) => {
      if (disposed) {
        fn();
      } else {
        unlisten = fn;
      }
    })
    .catch(() => {});

  onCleanup(() => {
    disposed = true;
    clearInterval(timer);
    if (unlisten) unlisten();
    stopAllNonStopAlarms();
  });
}
