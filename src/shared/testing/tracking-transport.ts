import { vi } from "vitest";
import { FakeTransport } from "./fake-transport";
import type { TransportConnectionState, UnlistenFn } from "../transport";

export class TrackingTransport extends FakeTransport {
  readonly selectionUnlisten = vi.fn();
  readonly connectionUnlisten = vi.fn();
  selectionRegistrationGate: Promise<void> | null = null;

  override async listen<T>(
    event: string,
    callback: (payload: T) => void,
  ): Promise<UnlistenFn> {
    if (event === "session_switched" && this.selectionRegistrationGate) {
      await this.selectionRegistrationGate;
    }
    const unlisten = await super.listen(event, callback);
    return () => {
      if (event === "session_switched") this.selectionUnlisten();
      unlisten();
    };
  }

  override onConnectionState(
    callback: (state: TransportConnectionState) => void,
  ): UnlistenFn {
    const unlisten = super.onConnectionState(callback);
    return () => {
      this.connectionUnlisten();
      unlisten();
    };
  }
}
