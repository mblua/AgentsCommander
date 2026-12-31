// The Reset - Clean - Close IPC contract.
// Mirrors `src-tauri/src/commands/session/reset_clean_close.rs`.
import { transport } from "./ipc";

export interface ResetCleanCloseOutcome {
  closed: boolean;
  workingCount: number;
  taskCleaned: boolean;
  taskError: string | null;
  clocksWarning: string | null;
}

// Literal command name: `ipc-contract.test.ts` checks name and arg keys against Rust.
export const ResetCleanCloseAPI = {
  coordinator: (id: string, confirmed: boolean): Promise<ResetCleanCloseOutcome> =>
    transport.invoke<ResetCleanCloseOutcome>("reset_clean_close_coordinator", { id, confirmed }),
};
