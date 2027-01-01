import type { Transport } from "../transport";

/** The transport shim that `src/shared/ipc.ts` gives to every factory in this folder. */
export type IpcTransport = Pick<Transport, "invoke" | "listen" | "emit">;
