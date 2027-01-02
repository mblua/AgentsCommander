// The per-agent `responseCloseHelpers` rules: their shape and limits.
import type { ResponseCloseHelper } from "./types";

/** Must match `MAX_RESPONSE_CLOSE_HELPERS` in Rust: a longer list approves nothing. */
export const MAX_RESPONSE_CLOSE_HELPERS = 16;
/** Must match `MAX_HELPER_PATTERN_BYTES` in Rust, which has the final word (UTF-8 bytes). */
export const MAX_HELPER_PATTERN_BYTES = 256;

/** Same rule as the Rust decode: exactly these two fields. */
export function isResponseCloseHelper(entry: unknown): entry is ResponseCloseHelper {
  if (typeof entry !== "object" || entry === null || Array.isArray(entry)) return false;
  const { pattern, enabled, ...rest } = entry as Record<string, unknown>;
  return typeof pattern === "string" && typeof enabled === "boolean"
    && Object.keys(rest).length === 0;
}
