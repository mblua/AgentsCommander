type ResizeHandler = (size: { cols: number; rows: number }) => void;

/** The inert surface and lifecycle every xterm double shares; suites add buffers and fences. */
export abstract class FakeTerminalBase {
  element: HTMLElement | null = null;
  disposed = false;
  protected resizeHandlers = new Set<ResizeHandler>();

  loadAddon(addon?: { activate?: (terminal: never) => void }): void {
    addon?.activate?.(this as never);
  }

  open(element: HTMLElement): void {
    this.element = element;
  }

  focus(): void {}

  dispose(): void {
    this.disposed = true;
    this.resizeHandlers.clear();
  }

  scrollToBottom(): void {}

  paste(): void {}

  attachCustomKeyEventHandler(): void {}

  hasSelection(): boolean {
    return false;
  }

  getSelection(): string {
    return "";
  }

  onResize(handler: ResizeHandler): { dispose: () => void } {
    this.resizeHandlers.add(handler);
    return { dispose: () => this.resizeHandlers.delete(handler) };
  }
}
