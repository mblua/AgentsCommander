import { createSignal } from "solid-js";
import { emit, listen } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import {
  resolveMessage,
  type LanguageCode,
  type MessageArgs,
  type MessageKey,
  type MessageValues,
} from "./language/message";
import { isTauri } from "./platform";

const STORAGE_KEY = "agentscommander.language";
const CHANGED_EVENT = "language_changed";
type LanguageChanged = { code: string; sender: string };

export const LANGUAGES: readonly { code: LanguageCode; name: string }[] = [
  { code: "en", name: "English" },
  { code: "es", name: "Español" },
];

const [language, applyLanguage] = createSignal<LanguageCode>("en");
export { language };

let started = false;
let announcements: Promise<void> = Promise.resolve();

function toLanguageCode(value: unknown): LanguageCode {
  return LANGUAGES.find((entry) => entry.code === value)?.code ?? "en";
}

function readSavedLanguage(): LanguageCode {
  try {
    return toLanguageCode(localStorage.getItem(STORAGE_KEY));
  } catch {
    return "en";
  }
}

export function message<Key extends MessageKey>(key: Key, ...args: MessageArgs<Key>): string;
export function message(key: MessageKey, values: MessageValues = {}): string {
  return resolveMessage(key, language(), values);
}

/** Returns false, with the language unchanged, when the choice cannot be saved. */
export function setLanguage(code: LanguageCode): boolean {
  try {
    localStorage.setItem(STORAGE_KEY, code);
  } catch (error) {
    console.error("[language] save failed", error);
    return false;
  }
  applyLanguage(code);
  if (isTauri) {
    // Separate emits may be reordered; the queue keeps the last choice last.
    announcements = announcements
      .then(() => emit(CHANGED_EVENT, { code, sender: getCurrentWebviewWindow().label }))
      .catch((error) => console.error("[language] announcement failed", error));
  }
  return true;
}

/** Applies the saved language synchronously, before its first await. Never rejects. */
export async function startLanguage(): Promise<void> {
  if (started) return;
  started = true;
  window.addEventListener("storage", (event) => {
    if (event.key === STORAGE_KEY || event.key === null) applyLanguage(readSavedLanguage());
  });
  applyLanguage(readSavedLanguage());
  if (!isTauri) return;

  let received = false;
  try {
    const ownLabel = getCurrentWebviewWindow().label;
    await listen<LanguageChanged>(CHANGED_EVENT, ({ payload }) => {
      // An echo of an earlier choice must not undo a newer one in the window that made it.
      if (payload.sender === ownLabel) return;
      received = true;
      applyLanguage(toLanguageCode(payload.code));
    });
    // A change sent before the listener was ready is only in storage. An event that
    // already arrived is newer than that read.
    if (!received) applyLanguage(readSavedLanguage());
  } catch (error) {
    console.error("[language] listener failed", error);
  }
}
