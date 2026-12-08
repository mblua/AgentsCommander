import type { Message } from "../catalog";

type Translation = Readonly<{ source: Message; text: Message }>;

// Each `source` is a hand-written copy of the English text this Spanish was reviewed against.
// Do not import the English catalog: the outdated check would then always pass.
export const statusBar = {
  "statusBar.detached": { source: "DETACHED", text: "SEPARADA" },
  "statusBar.voiceDisabled": {
    source: "Enable voice-to-text in Settings and set a Gemini API key to use this.",
    text:
      "Activa la conversión de voz a texto en Settings y configura " +
      "una clave de API de Gemini para usar esta función.",
  },
  "statusBar.releaseToStop": { source: "Release to stop", text: "Suelta para detener" },
  "statusBar.transcribing": { source: "Transcribing...", text: "Transcribiendo..." },
  "statusBar.holdToRecord": {
    source: "Hold to record ({shortcut})",
    text: "Mantén presionado para grabar ({shortcut})",
  },
  "statusBar.cancelRecording": { source: "Cancel recording", text: "Cancelar grabación" },
  "statusBar.watcherActivity": { source: "Watcher activity", text: "Actividad de los Watchers" },
  "statusBar.clearInput": {
    source: "Clear agent input ({shortcut})",
    text: "Borrar la entrada del agente ({shortcut})",
  },
  "statusBar.holdDelivery": {
    source: "Hold message delivery to this session",
    text: "Retener la entrega de mensajes a esta sesión",
  },
  "statusBar.holdDeliveryCount": {
    source: {
      one: "Hold message delivery to this session ({count} held)",
      other: "Hold message delivery to this session ({count} held)",
    },
    text: {
      one: "Retener la entrega de mensajes a esta sesión ({count} retenido)",
      many: "Retener la entrega de mensajes a esta sesión ({count} retenidos)",
      other: "Retener la entrega de mensajes a esta sesión ({count} retenidos)",
    },
  },
  "statusBar.releaseDeliveryCount": {
    source: {
      one: "Release held messages and resume delivery ({count} held)",
      other: "Release held messages and resume delivery ({count} held)",
    },
    text: {
      one: "Liberar los mensajes retenidos y reanudar la entrega ({count} retenido)",
      many: "Liberar los mensajes retenidos y reanudar la entrega ({count} retenidos)",
      other: "Liberar los mensajes retenidos y reanudar la entrega ({count} retenidos)",
    },
  },
} satisfies Record<string, Translation>;
