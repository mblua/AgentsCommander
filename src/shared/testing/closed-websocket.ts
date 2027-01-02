// Installs a WebSocket that never connects.
// Import it before any module that connects while loading.
export {};

class ClosedWebSocket {
  static readonly CONNECTING = 0;
  static readonly OPEN = 1;
  static readonly CLOSING = 2;
  static readonly CLOSED = 3;

  readonly url: string;
  binaryType: BinaryType = "blob";
  readyState = ClosedWebSocket.CLOSED;

  constructor(url: string) {
    this.url = url;
  }

  send(): void {
    // A closed socket drops what it is given.
  }

  close(): void {
    this.readyState = ClosedWebSocket.CLOSED;
  }
}

Object.defineProperty(globalThis, "WebSocket", {
  configurable: true,
  writable: true,
  value: ClosedWebSocket,
});
