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

  focus(): void {
    // Inert: the double never takes the focus.
  }

  dispose(): void {
    this.disposed = true;
    this.resizeHandlers.clear();
  }

  scrollToBottom(): void {
    // Inert: the double has no viewport to scroll.
  }

  paste(): void {
    // Inert: pasted text goes nowhere.
  }

  attachCustomKeyEventHandler(): void {
    // Inert: the double receives no key events.
  }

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
