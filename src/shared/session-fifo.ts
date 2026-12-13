export type SessionAction = "message" | "handoff" | "close" | "purge";

export interface SessionTiming {
  queueTimeoutSeconds: number;
  inactivityRequiredTime: number;
}

export type SessionFifo = Record<SessionAction, SessionTiming>;
