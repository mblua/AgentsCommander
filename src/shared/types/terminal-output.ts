// ── terminal output wire payload ──────────────────────────────────────

/**
 * The flat `pty_output` payload, restored from the broadcast push
 * architecture (`4de8e11`). `sequence` is a NUMBER, not a canonical decimal
 * string: the reconcile is `event.sequence <= snapshot.sequence`, and a string
 * comparison there is lexicographic, so `"9" <= "10"` would be false and the
 * watermark would silently break past sequence 9.
 *
 * The field is absent when the backend's parser is unavailable; such a chunk
 * is written live with no reconcile (live PTY bytes are never gated).
 */
export interface PtyOutputEvent {
  sessionId: string;
  data: number[];
  sequence?: number;
}

export interface PtyViewport {
  cols: number;
  rows: number;
}

export interface PtyScreenSnapshot {
  sessionId: string;
  data: number[];
  rows: number | null;
  cols: number | null;
  sequence: number;
}

/** The per-session typing-hold padlock snapshot returned by
 *  `get_typing_hold` / `toggle_typing_hold`. `closed` is the EFFECTIVE hold
 *  (manual padlock or the natural typing window) and `heldCount` is the number of
 *  unique peer wake messages currently deferred for the session. The backend is
 *  authoritative for both; the UI never infers or counts them locally. */
export interface TypingHoldSnapshot {
  closed: boolean;
  heldCount: number;
}
