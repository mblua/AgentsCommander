import type { IpcTransport } from "./ipc-transport";
import type { BridgeInfo } from "../types";

export const createTelegramAPI = (transport: IpcTransport) => ({
  attach: (sessionId: string, botId: string) =>
    transport.invoke<BridgeInfo>("telegram_attach", { sessionId, botId }),

  detach: (sessionId: string) => transport.invoke<void>("telegram_detach", { sessionId }),

  listBridges: () => transport.invoke<BridgeInfo[]>("telegram_list_bridges"),

  getBridge: (sessionId: string) =>
    transport.invoke<BridgeInfo | null>("telegram_get_bridge", { sessionId }),

  sendTest: (token: string) => transport.invoke<number>("telegram_send_test", { token }),

  sendImage: (botId: string, path: string, caption?: string) =>
    transport.invoke<void>("telegram_send_image", { botId, path, caption }),
});
