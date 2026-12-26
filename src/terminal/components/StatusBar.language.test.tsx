// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// Both sides of the `isTauri` gate in one file, like the watcher-activity suite.
let tauriEnvironment = true;
vi.mock("../../shared/platform", () => ({
  get isTauri() {
    return tauriEnvironment;
  },
  get isBrowser() {
    return !tauriEnvironment;
  },
  isWindows: false,
}));

// `language.ts` announces a choice through these two modules on the desktop.
vi.mock("@tauri-apps/api/event", () => ({
  emit: vi.fn(() => Promise.resolve()),
  listen: vi.fn(() => Promise.resolve(() => {})),
}));
vi.mock("@tauri-apps/api/webviewWindow", () => ({
  getCurrentWebviewWindow: () => ({ label: "terminal" }),
}));

// Signals stand in for the recorder and the settings store, so every state can be shown.
const voice = vi.hoisted(() => ({
  state: null as null | {
    setRecording: (id: string | null) => void;
    setProcessing: (id: string | null) => void;
    setSeconds: (seconds: number) => void;
    setMicError: (error: string | null) => void;
    setVoiceEnabled: (enabled: boolean) => void;
  },
}));
vi.mock("../../shared/voice-recorder", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../shared/voice-recorder")>();
  const { createSignal } = await import("solid-js");
  const [recordingSessionId, setRecording] = createSignal<string | null>(null);
  const [processingSessionId, setProcessing] = createSignal<string | null>(null);
  const [recordingSeconds, setSeconds] = createSignal(0);
  const [micError, setMicError] = createSignal<string | null>(null);
  voice.state = {
    ...voice.state!,
    setRecording,
    setProcessing,
    setSeconds,
    setMicError,
  };
  return {
    formatRecordingTime: actual.formatRecordingTime,
    voiceRecorder: {
      recordingSessionId,
      processingSessionId,
      recordingSeconds,
      micError,
      start: vi.fn(() => Promise.resolve()),
      stop: vi.fn(),
      cancel: vi.fn(),
    },
  };
});
vi.mock("../../shared/stores/settings", async () => {
  const { createSignal } = await import("solid-js");
  const [voiceEnabled, setVoiceEnabled] = createSignal(false);
  voice.state = { ...voice.state!, setVoiceEnabled };
  return {
    settingsStore: {
      get voiceEnabled() {
        return voiceEnabled();
      },
    },
  };
});

// Node 25+ defines its own `globalThis.localStorage`, which is `undefined`
// without `--localstorage-file`; point it at jsdom's Storage explicitly.
vi.stubGlobal(
  "localStorage",
  (globalThis as unknown as { jsdom: { window: Window } }).jsdom.window.localStorage,
);

import StatusBar from "./StatusBar";
import { terminalStore } from "../stores/terminal";
import { setLanguage } from "../../shared/language";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  installBrowserDomStubs,
  renderWithFakeTransport,
  resetUiStoresForTests,
  waitFor,
} from "../../shared/testing/ui-harness";

const tid = (id: string) => `[data-ac-testid="${id}"]`;
const MIC = ".status-bar-btn-mic";
const CANCEL = ".status-bar-btn-mic-cancel";
const CLEAR = tid("statusBar.clear");
const HOLD = tid("statusBar.typingHold");
const WATCHERS = tid("statusBar.watchers");

const TEXT = {
  en: {
    detached: "DETACHED",
    voiceDisabled: "Enable voice-to-text in Settings and set a Gemini API key to use this.",
    releaseToStop: "Release to stop",
    transcribing: "Transcribing...",
    holdToRecord: "Hold to record (Ctrl+Shift+R)",
    cancelRecording: "Cancel recording",
    watcherActivity: "Watcher activity",
    holdDelivery: "Hold message delivery to this session",
    clearInput: "Clear agent input (Ctrl+U)",
  },
  es: {
    detached: "SEPARADA",
    voiceDisabled:
      "Activa la conversión de voz a texto en Settings y configura " +
      "una clave de API de Gemini para usar esta función.",
    releaseToStop: "Suelta para detener",
    transcribing: "Transcribiendo...",
    holdToRecord: "Mantén presionado para grabar (Ctrl+Shift+R)",
    cancelRecording: "Cancelar grabación",
    watcherActivity: "Actividad de los Watchers",
    holdDelivery: "Retener la entrega de mensajes a esta sesión",
    clearInput: "Borrar la entrada del agente (Ctrl+U)",
  },
};

const COUNTS = {
  open: {
    en: [
      "Hold message delivery to this session (0 held)",
      "Hold message delivery to this session (1 held)",
      "Hold message delivery to this session (2 held)",
    ],
    es: [
      "Retener la entrega de mensajes a esta sesión (0 retenidos)",
      "Retener la entrega de mensajes a esta sesión (1 retenido)",
      "Retener la entrega de mensajes a esta sesión (2 retenidos)",
    ],
  },
  closed: {
    en: [
      "Release held messages and resume delivery (0 held)",
      "Release held messages and resume delivery (1 held)",
      "Release held messages and resume delivery (2 held)",
    ],
    es: [
      "Liberar los mensajes retenidos y reanudar la entrega (0 retenidos)",
      "Liberar los mensajes retenidos y reanudar la entrega (1 retenido)",
      "Liberar los mensajes retenidos y reanudar la entrega (2 retenidos)",
    ],
  },
};

type Lang = keyof typeof TEXT;

describe("the StatusBar in English and Spanish", () => {
  let cleanupDom: (() => void) | null = null;

  beforeEach(() => {
    cleanupDom = installBrowserDomStubs();
    resetUiStoresForTests();
    tauriEnvironment = true;
    localStorage.clear();
    expect(setLanguage("en")).toBe(true);
  });

  afterEach(() => {
    vi.restoreAllMocks();
    setLanguage("en");
    localStorage.clear();
    voice.state!.setRecording(null);
    voice.state!.setProcessing(null);
    voice.state!.setSeconds(0);
    voice.state!.setMicError(null);
    voice.state!.setVoiceEnabled(false);
    cleanupDom?.();
    cleanupDom = null;
    resetUiStoresForTests();
    terminalStore.setActiveSessionForTests(null);
    document.body.replaceChildren();
  });

  function renderBar(fake: FakeTransport, detached = false) {
    return renderWithFakeTransport(() => <StatusBar detached={detached} />, fake);
  }

  function noSnapshot(): FakeTransport {
    const fake = new FakeTransport();
    fake.reject("get_typing_hold", "no snapshot");
    return fake;
  }

  function title(root: HTMLElement, selector: string): string | null {
    return root.querySelector(selector)?.getAttribute("title") ?? null;
  }

  it("Live change: switches every message and state without remounting", async () => {
    terminalStore.setActiveSessionForTests("session-1");
    const rendered = renderBar(noSnapshot(), true);
    const { root } = rendered;
    const bar = root.querySelector(".status-bar")!;
    try {
      const check = (lang: Lang) => {
        const t = TEXT[lang];
        expect(root.querySelector(tid("statusBar.detached"))?.textContent).toBe(t.detached);
        expect(title(root, WATCHERS)).toBe(t.watcherActivity);
        expect(title(root, CLEAR)).toBe(t.clearInput);
        expect(title(root, HOLD)).toBe(t.holdDelivery);
        expect(root.querySelector(HOLD)?.getAttribute("aria-label")).toBe(t.holdDelivery);
        // Disabled microphone.
        voice.state!.setVoiceEnabled(false);
        expect(title(root, MIC)).toBe(t.voiceDisabled);
        // Idle.
        voice.state!.setVoiceEnabled(true);
        expect(title(root, MIC)).toBe(t.holdToRecord);
        // Recording, with the cancel button.
        voice.state!.setRecording("session-1");
        expect(title(root, MIC)).toBe(t.releaseToStop);
        expect(title(root, CANCEL)).toBe(t.cancelRecording);
        voice.state!.setRecording(null);
        // Processing: the title and the status item.
        voice.state!.setProcessing("session-1");
        expect(title(root, MIC)).toBe(t.transcribing);
        expect(root.querySelector(".status-bar-processing")?.textContent).toBe(t.transcribing);
        voice.state!.setProcessing(null);
      };
      check("en");
      setLanguage("es");
      expect(root.querySelector(".status-bar")).toBe(bar);
      check("es");
      setLanguage("en");
      expect(root.querySelector(".status-bar")).toBe(bar);
      check("en");
    } finally {
      rendered.cleanup();
    }
  });

  it.each([
    ["open", false],
    ["closed", true],
  ] as const)("Counts: %s holds at 0, 1 and 2 in both languages", async (state, closed) => {
    terminalStore.setActiveSessionForTests("session-1");
    for (const count of [0, 1, 2]) {
      const fake = new FakeTransport();
      fake.resolve("get_typing_hold", { closed, heldCount: count });
      const rendered = renderBar(fake);
      try {
        const button = () => rendered.root.querySelector(HOLD)!;
        for (const lang of ["en", "es", "en"] as const) {
          setLanguage(lang);
          const expected = COUNTS[state][lang][count];
          await waitFor(() => expect(button().getAttribute("title")).toBe(expected));
          expect(button().getAttribute("aria-label")).toBe(expected);
        }
      } finally {
        rendered.cleanup();
      }
    }
  });

  it("Counts: shows no count without a snapshot", async () => {
    terminalStore.setActiveSessionForTests("session-1");
    const rendered = renderBar(noSnapshot());
    try {
      for (const lang of ["en", "es"] as const) {
        setLanguage(lang);
        const button = rendered.root.querySelector(HOLD)!;
        expect(button.getAttribute("title")).toBe(TEXT[lang].holdDelivery);
        expect(button.getAttribute("aria-label")).toBe(TEXT[lang].holdDelivery);
        expect(rendered.root.querySelector(".status-bar-hold-count")).toBeNull();
      }
    } finally {
      rendered.cleanup();
    }
  });

  it("Automation: Clear's detail equals its title and the badge is marked", () => {
    terminalStore.setActiveSessionForTests("session-1");
    const rendered = renderBar(noSnapshot(), true);
    try {
      for (const lang of ["en", "es"] as const) {
        setLanguage(lang);
        const clear = rendered.root.querySelector(CLEAR)!;
        expect(clear.getAttribute("data-ac-detail")).toBe(TEXT[lang].clearInput);
        expect(clear.getAttribute("data-ac-detail")).toBe(clear.getAttribute("title"));
        expect(clear.getAttribute("data-ac-role")).toBe("button");
        const badge = rendered.root.querySelector(tid("statusBar.detached"))!;
        expect(badge.getAttribute("data-ac-role")).toBe("text");
        expect(badge.textContent).toBe(TEXT[lang].detached);
      }
    } finally {
      rendered.cleanup();
    }
  });

  it("Browser: Spanish Clear title and no desktop-only buttons", () => {
    tauriEnvironment = false;
    terminalStore.setActiveSessionForTests("session-1");
    const rendered = renderBar(new FakeTransport());
    try {
      setLanguage("es");
      expect(title(rendered.root, CLEAR)).toBe(TEXT.es.clearInput);
      expect(rendered.root.querySelector(WATCHERS)).toBeNull();
      expect(rendered.root.querySelector(HOLD)).toBeNull();
    } finally {
      rendered.cleanup();
    }
  });

  it("Unchanged: command, time, error, shortcuts, pressed state and test IDs", async () => {
    terminalStore.setActiveSessionForTests("session-1");
    vi.spyOn(terminalStore, "activeShell", "get").mockReturnValue("bash");
    vi.spyOn(terminalStore, "activeShellArgs", "get").mockReturnValue(["-l"]);
    const fake = new FakeTransport();
    fake.resolve("get_typing_hold", { closed: true, heldCount: 2 });
    const rendered = renderBar(fake);
    const { root } = rendered;
    try {
      voice.state!.setVoiceEnabled(true);
      voice.state!.setRecording("session-1");
      voice.state!.setSeconds(75);
      voice.state!.setMicError("Microphone not found");
      const pressed = () => root.querySelector(HOLD)?.getAttribute("aria-pressed");
      await waitFor(() => expect(pressed()).toBe("true"));
      for (const lang of ["en", "es"] as const) {
        setLanguage(lang);
        expect(root.querySelector(".status-bar-command")?.textContent).toBe("bash -l");
        expect(root.querySelector(".status-bar-recording")?.textContent).toBe("1:15");
        expect(root.querySelector(".status-bar-error")?.textContent?.trim())
          .toBe("Microphone not found");
        expect(title(root, CLEAR)).toContain("(Ctrl+U)");
        expect(root.querySelector(HOLD)?.getAttribute("aria-pressed")).toBe("true");
        expect(root.querySelector(WATCHERS)).toBeTruthy();
        expect(root.querySelector(tid("statusBar.typingHoldIcon"))).toBeTruthy();
      }
      voice.state!.setRecording(null);
      expect(title(root, MIC)).toBe(TEXT.es.holdToRecord);
      expect(title(root, MIC)).toContain("(Ctrl+Shift+R)");
    } finally {
      rendered.cleanup();
    }
  });

  it("lang: the root follows the language and the other marks stay", () => {
    document.documentElement.lang = "en";
    terminalStore.setActiveSessionForTests("session-1");
    vi.spyOn(terminalStore, "activeShell", "get").mockReturnValue("bash");
    vi.spyOn(terminalStore, "activeShellArgs", "get").mockReturnValue([]);
    voice.state!.setMicError("Microphone not found");
    const rendered = renderBar(noSnapshot());
    const { root } = rendered;
    try {
      for (const lang of ["en", "es", "en"] as const) {
        setLanguage(lang);
        expect(root.querySelector(".status-bar")?.getAttribute("lang")).toBe(lang);
        expect(root.querySelector(".status-bar-command")?.getAttribute("lang")).toBe("");
        expect(root.querySelector(".status-bar-error")?.getAttribute("lang")).toBe("en");
        expect(document.documentElement.lang).toBe("en");
      }
    } finally {
      rendered.cleanup();
    }
  });
});
