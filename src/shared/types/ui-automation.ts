export type UiAutomationAction =
  | "query"
  | "click"
  | "contextClick"
  | "hover"
  | "setValue"
  | "typeText"
  | "backend"
  | "terminal"
  | "pointer"
  | "key";

export interface UiAutomationRequest<
  A extends UiAutomationAction = Exclude<UiAutomationAction, "terminal">,
> {
  requestId: string;
  token: string;
  window: string;
  action: A;
  selector: string;
  value?: string | null;
  expiresAtUnixMs?: number | null;
}

export interface UiAutomationTargetRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface UiAutomationTarget {
  testId: string;
  role: string | null;
  state: string | null;
  metadata: Record<string, string>;
  tag: string;
  text: string;
  visible: boolean;
  disabled: boolean;
  checked: boolean | null;
  selected: boolean | null;
  pressed: boolean | null;
  expanded: boolean | null;
  rect: UiAutomationTargetRect | null;
}

export const MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT =
  "main-terminal-layout-pulse-request";

export type MainTerminalLayoutGeometry = {
  hostWidth: number;
  cols: number;
  rows: number;
};

export type MainTerminalLayoutObserverAck = {
  epoch: number;
  first: MainTerminalLayoutGeometry;
  second: MainTerminalLayoutGeometry;
};

export type MainTerminalLayoutPulseSample = MainTerminalLayoutGeometry & {
  observedObserverEpoch: number;
  completedObserverAck: MainTerminalLayoutObserverAck | null;
};

export type MainTerminalLayoutPulseStatus =
  | "completed"
  | "skipped"
  | "cancelled"
  | "failed";

export type MainTerminalLayoutPulseReason =
  | "completed"
  | "unhandled"
  | "busy"
  | "dragging"
  | "persistence_owned"
  | "invalid_sample"
  | "clamped"
  | "stale"
  | "width_changed"
  | "teardown"
  | "initialization_timeout"
  | "request_timeout"
  | "expanded_timeout"
  | "restore_timeout"
  | "exception";

export type MainTerminalLayoutPulsePhaseTrace = {
  sidebarWidth: number | null;
  hostWidth: number | null;
  cols: number | null;
  rows: number | null;
  baselineObservedEpoch: number | null;
  completedObserverAck: MainTerminalLayoutObserverAck | null;
};

export type MainTerminalLayoutPulseTrace = {
  version: 1;
  requestId: number;
  sessionId: string;
  attachGeneration: number;
  status: MainTerminalLayoutPulseStatus;
  reason: MainTerminalLayoutPulseReason;
  original: MainTerminalLayoutPulsePhaseTrace;
  expanded: MainTerminalLayoutPulsePhaseTrace;
  restored: MainTerminalLayoutPulsePhaseTrace;
  dwellMs: number;
  settingsWritesDelta: number;
};

export type MainTerminalLayoutPulseResult = {
  status: MainTerminalLayoutPulseStatus;
  reason: MainTerminalLayoutPulseReason;
  trace: MainTerminalLayoutPulseTrace;
};

export type MainTerminalLayoutPulseRequest = {
  requestId: number;
  sessionId: string;
  attachGeneration: number;
  accepted: boolean;
  sample: () => MainTerminalLayoutPulseSample | null;
  complete: (result: MainTerminalLayoutPulseResult) => void;
};

export interface UiTerminalAutomationTarget {
  sessionId: string;
  baseY: number;
  viewportY: number;
  length: number;
  cols: number;
  rows: number;
  type: "normal" | "alternate";
  atBottom: boolean;
  layoutPulse?: MainTerminalLayoutPulseTrace | null;
}

export interface UiAutomationDiagnostics {
  devicePixelRatio: number;
  viewport: { width: number; height: number };
  topmost?: UiAutomationTarget | null;
  expiresAtUnixMs?: number | null;
  nowUnixMs?: number;
  hover?: {
    from: string | null;
    to: string | null;
    changed: boolean;
    staleFrom?: boolean;
    reason?: "not_hovered";
    events: string[];
  };
  pointer?: {
    operation: "down" | "move" | "up" | "cancel";
    position: "center" | "top" | "bottom" | null;
    pointerId: 1;
    source: string | null;
    at: string | null;
    clientX: number;
    clientY: number;
    events: string[];
    defaultPrevented: boolean;
  };
  key?: {
    key: string;
    code: string;
    ctrlKey: boolean;
    altKey: boolean;
    shiftKey: boolean;
    metaKey: boolean;
    focused: boolean;
    events: string[];
    defaultPrevented: boolean;
  };
}

type UiAutomationSuccessResponse<A extends UiAutomationAction> =
  A extends "terminal"
    ? {
        ok: true;
        requestId: string;
        window: string;
        action: "terminal";
        selector: string;
        target: UiTerminalAutomationTarget;
        diagnostics?: UiAutomationDiagnostics;
      }
    : {
        ok: true;
        requestId: string;
        window: string;
        action: Exclude<A, "terminal">;
        selector: string;
        target: UiAutomationTarget;
        diagnostics?: UiAutomationDiagnostics;
      };

export type UiAutomationResponse<
  A extends UiAutomationAction = Exclude<UiAutomationAction, "terminal">,
> =
  | UiAutomationSuccessResponse<A>
  | {
      ok: false;
      requestId: string;
      window: string;
      action: A;
      selector: string;
      error:
        | "missing_selector"
        | "duplicate_selector"
        | "target_hidden"
        | "target_obscured"
        | "target_disabled"
        | "timeout"
        | "unsupported_action"
        | "value_not_supported"
        | "terminal_controller_unavailable"
        | "terminal_target_mismatch"
        | "terminal_entry_stale"
        | "terminal_session_not_visible"
        | "automation_bridge_exception"
        | "pointer_not_down"
        | "pointer_already_down"
        | "pointer_source_detached"
        | "listener_exception";
      message: string;
      available?: UiAutomationTarget[];
      diagnostics?: UiAutomationDiagnostics;
    };
