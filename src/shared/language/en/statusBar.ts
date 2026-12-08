import type { Message } from "../catalog";

export const statusBar = {
  "statusBar.detached": "DETACHED",
  "statusBar.voiceDisabled":
    "Enable voice-to-text in Settings and set a Gemini API key to use this.",
  "statusBar.releaseToStop": "Release to stop",
  "statusBar.transcribing": "Transcribing...",
  "statusBar.holdToRecord": "Hold to record ({shortcut})",
  "statusBar.cancelRecording": "Cancel recording",
  "statusBar.watcherActivity": "Watcher activity",
  "statusBar.clearInput": "Clear agent input ({shortcut})",
  "statusBar.holdDelivery": "Hold message delivery to this session",
  "statusBar.holdDeliveryCount": {
    one: "Hold message delivery to this session ({count} held)",
    other: "Hold message delivery to this session ({count} held)",
  },
  "statusBar.releaseDeliveryCount": {
    one: "Release held messages and resume delivery ({count} held)",
    other: "Release held messages and resume delivery ({count} held)",
  },
} as const satisfies Record<string, Message>;
