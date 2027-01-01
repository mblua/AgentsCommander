import type { UnlistenFn } from "../transport";
import type { BridgeInfo } from "../types";
import type { IpcTransport } from "./ipc-transport";

export const createTelegramAPI = (transport: IpcTransport) => ({
  attach: (sessionId: string, botId: string) =>
    transport.invoke<BridgeInfo>("telegram_attach", { sessionId, botId }),

  detach: (sessionId: string) =>
    transport.invoke<void>("telegram_detach", { sessionId }),

  listBridges: () => transport.invoke<BridgeInfo[]>("telegram_list_bridges"),

  getBridge: (sessionId: string) =>
    transport.invoke<BridgeInfo | null>("telegram_get_bridge", { sessionId }),

  sendTest: (token: string) =>
    transport.invoke<number>("telegram_send_test", { token }),

  sendImage: (botId: string, path: string, caption?: string) =>
    transport.invoke<void>("telegram_send_image", { botId, path, caption }),
});

export const createTelegramEvents = (transport: IpcTransport) => ({
  onTelegramBridgeAttached: (
    callback: (data: BridgeInfo) => void
  ): Promise<UnlistenFn> =>
    transport.listen<BridgeInfo>("telegram_bridge_attached", callback),

  onTelegramBridgeDetached: (
    callback: (data: { sessionId: string }) => void
  ): Promise<UnlistenFn> =>
    transport.listen<{ sessionId: string }>(
      "telegram_bridge_detached",
      callback
    ),

  onTelegramBridgeError: (
    callback: (data: { sessionId: string; error: string }) => void
  ): Promise<UnlistenFn> =>
    transport.listen<{ sessionId: string; error: string }>(
      "telegram_bridge_error",
      callback
    ),

  onTelegramIncoming: (
    callback: (data: { sessionId: string; text: string; from: string }) => void
  ): Promise<UnlistenFn> =>
    transport.listen<{ sessionId: string; text: string; from: string }>(
      "telegram_incoming",
      callback
    ),
});
