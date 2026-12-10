import type { Transport } from "../transport";

/** The transport shim that `src/shared/ipc.ts` hands to every IPC factory. */
export type IpcTransport = Pick<Transport, "invoke" | "listen" | "emit">;
