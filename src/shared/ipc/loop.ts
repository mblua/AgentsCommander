import type { UnlistenFn } from "../transport";
import type {
  LoopConfigDetails,
  LoopCreateInput,
  LoopCronPreview,
  LoopEventPayload,
  UnresolvedLoopTarget,
  LoopUpdateInput,
} from "../types";
import type { IpcTransport } from "./ipc-transport";

export const createLoopAPI = (transport: IpcTransport) => ({
  create: (projectPath: string, input: LoopCreateInput) =>
    transport.invoke<LoopConfigDetails>("create_loop", {
      request: {
        projectPath,
        id: input.id ?? null,
        name: input.name,
        expr: input.expr,
        workgroup: input.workgroup,
        promptBody: input.promptBody,
        busyCoordinator: input.busyCoordinator ?? null,
        sessionStart: input.sessionStart ?? null,
        enabled: input.enabled ?? null,
      },
    }),

  update: (projectPath: string, id: string, input: LoopUpdateInput) =>
    transport.invoke<LoopConfigDetails>("update_loop", {
      request: {
        projectPath,
        id,
        name: input.name ?? null,
        expr: input.expr ?? null,
        workgroup: input.workgroup ?? null,
        promptBody: input.promptBody ?? null,
        busyCoordinator: input.busyCoordinator ?? null,
        sessionStart: input.sessionStart ?? null,
        enabled: input.enabled ?? null,
      },
    }),

  delete: (projectPath: string, id: string) =>
    transport.invoke<void>("delete_loop", { projectPath, id }),

  setEnabled: (projectPath: string, id: string, enabled: boolean) =>
    transport.invoke<LoopConfigDetails>("toggle_loop", {
      projectPath,
      id,
      enabled,
    }),

  runNow: (projectPath: string, id: string) =>
    transport.invoke<LoopConfigDetails>("run_loop_now", { projectPath, id }),

  getConfig: (projectPath: string, id: string) =>
    transport.invoke<LoopConfigDetails>("get_loop_config", { projectPath, id }),

  listUnresolvedTargets: () =>
    transport.invoke<UnresolvedLoopTarget[]>("list_unresolved_loop_targets"),

  previewCron: (expr: string) =>
    transport.invoke<LoopCronPreview>("preview_loop_cron", { expr }),
});

export const createLoopEvents = (transport: IpcTransport) => ({
  onLoopEvent: (
    callback: (data: LoopEventPayload) => void
  ): Promise<UnlistenFn> =>
    transport.listen<LoopEventPayload>("loop_event", callback),
});
