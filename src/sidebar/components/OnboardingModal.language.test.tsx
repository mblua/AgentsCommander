// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// `language.ts` imports these on the desktop path; jsdom runs the browser path.
vi.mock("@tauri-apps/api/event", () => ({
  emit: vi.fn(() => Promise.resolve()),
  listen: vi.fn(() => Promise.resolve(() => {})),
}));
vi.mock("@tauri-apps/api/webviewWindow", () => ({
  getCurrentWebviewWindow: () => ({ label: "sidebar" }),
}));

// Node 25+ defines its own `globalThis.localStorage`, which is `undefined`
// without `--localstorage-file`; point it at jsdom's Storage explicitly.
vi.stubGlobal(
  "localStorage",
  (globalThis as unknown as { jsdom: { window: Window } }).jsdom.window.localStorage,
);

vi.mock("../../shared/ipc", () => ({
  SettingsAPI: { get: vi.fn(), update: vi.fn() },
  CodingAgentsAPI: {
    getCatalogReport: vi.fn(),
    listReseedableCommands: vi.fn(),
    reseedDefault: vi.fn(),
    welcomeStatus: vi.fn(),
    install: vi.fn(),
  },
  onCodingAgentInstallFinished: vi.fn(),
}));

vi.mock("../../shared/stores/settings", async () => {
  const { createTestSettingsStore } = await import("../../shared/testing/base-settings");
  return { settingsStore: createTestSettingsStore(vi.fn()) };
});

import { render } from "solid-js/web";
import OnboardingModal from "./OnboardingModal";
import LanguageSetting from "./settings/LanguageSetting";
import ToastHost from "../../shared/components/ToastHost";
import { language, setLanguage } from "../../shared/language";
import { toastStore } from "../../shared/stores/toasts";
import { settingsStore } from "../../shared/stores/settings";
import { CodingAgentsAPI, SettingsAPI, onCodingAgentInstallFinished } from "../../shared/ipc";
import { codingAgentsStore } from "../stores/coding-agents";
import { onboardingPendingSettings } from "../../shared/testing/base-settings";
import type {
  AppSettings,
  CatalogReport,
  CodingAgentDefinition,
  CodingAgentInstallFinished,
  CodingAgentWelcomeStatus,
  SettingsSnapshot,
} from "../../shared/types";

type Lang = "en" | "es";
type Handler = (payload: CodingAgentInstallFinished) => void;

const STORAGE_KEY = "agentscommander.language";
const CODEX_INSTALL = "npm install -g @openai/codex";

function agent(key: string, label: string, description: string): CodingAgentDefinition {
  return {
    key,
    label,
    description,
    color: "#10b981",
    command: key,
    envs: [],
    isolatedHome: false,
    removable: true,
    updateCommands: [],
    autoUpdate: false,
  };
}

const CATALOG = [
  agent("codex", "Codex", "Coding Agent by OpenAI"),
  agent("helper", "Helper", "Terminal helper"),
  agent("gem", "Gem", "Coding Agent by Gemfolk"),
];
const STATUS: CodingAgentWelcomeStatus[] = [
  { key: "codex", installed: false, testedLevel: "high", installCommand: CODEX_INSTALL },
  { key: "helper", installed: true, testedLevel: "low", installCommand: null },
  { key: "gem", installed: false, testedLevel: "medium", installCommand: null },
];

function report(overrides: Partial<CatalogReport> = {}): CatalogReport {
  const base = { primaryProjectRoot: null, sourcePath: null, warnings: [], unavailable: null };
  return { ...base, catalog: CATALOG, ...overrides };
}

/** A promise the test settles by hand. */
function control<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((ok, fail) => {
    resolve = ok;
    reject = fail;
  });
  return { promise, resolve, reject };
}

async function settle(): Promise<void> {
  await Promise.resolve();
  await new Promise<void>((resolve) => setTimeout(resolve, 0));
}

const $ = <T extends HTMLElement = HTMLElement>(id: string) =>
  document.querySelector<T>(`[data-ac-testid="${id}"]`);
const text = (id: string) => $(id)?.textContent ?? null;
const attr = (id: string, name: string) => $(id)?.getAttribute(name) ?? null;
const card = (key: string) => $<HTMLButtonElement>(`onboarding.agentPreset.${key}`)!;
const select = () => $<HTMLSelectElement>("onboarding.language")!;
const overlay = () => $("onboarding.overlay")!;
const modal = () => $("onboarding.modal")!;

function choose(target: HTMLSelectElement, code: Lang): void {
  target.value = code;
  target.dispatchEvent(new Event("change", { bubbles: true }));
}

function type(id: string, value: string): void {
  const field = $<HTMLInputElement>(id)!;
  field.value = value;
  field.dispatchEvent(new Event("input", { bubbles: true }));
}

/** Sends a key to the element and returns whether the default was prevented. */
function key(target: Element, name: string, shiftKey = false): boolean {
  const event = new KeyboardEvent("keydown", {
    key: name,
    shiftKey,
    bubbles: true,
    cancelable: true,
  });
  return !target.dispatchEvent(event);
}

/** Checks `read` in English, Spanish and English again, without closing the dialog. */
function inBoth<T>(read: () => T, en: T, es: T): void {
  expect(read()).toEqual(en);
  choose(select(), "es");
  expect(read()).toEqual(es);
  choose(select(), "en");
  expect(read()).toEqual(en);
}

function failStorage() {
  return vi.spyOn(Object.getPrototypeOf(localStorage), "setItem").mockImplementation(() => {
    throw new Error("quota exceeded");
  });
}

let disposers: (() => void)[] = [];

async function open(extra?: () => unknown) {
  const onClose = vi.fn();
  const root = document.createElement("div");
  document.body.append(root);
  disposers.push(
    render(
      () => (
        <>
          <OnboardingModal onClose={onClose} />
          <ToastHost />
          {extra?.()}
        </>
      ),
      root,
    ),
  );
  await settle();
  return { onClose };
}

function setSettings(overrides: Partial<AppSettings> = {}): void {
  (settingsStore as { current: AppSettings | null }).current = onboardingPendingSettings(overrides);
}

describe("the Welcome dialog language", () => {
  beforeEach(() => {
    codingAgentsStore.resetForTests();
    toastStore.clear();
    localStorage.clear();
    expect(setLanguage("en")).toBe(true);
    document.documentElement.lang = "en";
    setSettings();
    vi.mocked(SettingsAPI.get).mockResolvedValue(onboardingPendingSettings() as SettingsSnapshot);
    vi.mocked(SettingsAPI.update).mockResolvedValue(undefined);
    vi.mocked(CodingAgentsAPI.getCatalogReport).mockResolvedValue(report());
    vi.mocked(CodingAgentsAPI.listReseedableCommands).mockResolvedValue([]);
    vi.mocked(CodingAgentsAPI.welcomeStatus).mockResolvedValue(STATUS);
    vi.mocked(CodingAgentsAPI.install).mockResolvedValue(undefined);
    vi.mocked(onCodingAgentInstallFinished).mockResolvedValue(() => {});
  });

  afterEach(() => {
    disposers.forEach((dispose) => dispose());
    disposers = [];
    document.body.replaceChildren();
    vi.restoreAllMocks();
    vi.clearAllMocks();
    toastStore.clear();
    setLanguage("en");
    localStorage.clear();
    codingAgentsStore.resetForTests();
  });

  it("Place and live change", async () => {
    await open();
    const focusable = modal().querySelectorAll("button, input, select, [tabindex]");
    expect(focusable[0]).toBe(select());
    const intro = modal().querySelector(".onboarding-welcome")!;
    expect(select().compareDocumentPosition(intro) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

    card("custom").click();
    await settle();
    type("onboarding.custom.label", "Mine");
    type("onboarding.custom.command", "mine --go");
    const nodes = [modal(), card("custom"), intro, $("onboarding.custom.label")];
    const view = () => ({
      title: modal().querySelector(".agent-modal-title")?.textContent,
      intro: intro.textContent,
      name: modal().getAttribute("aria-label"),
      help: select().parentElement?.querySelector(".settings-hint")?.textContent,
      cancel: text("onboarding.cancel"),
      confirm: text("onboarding.confirm"),
      selected: card("custom").getAttribute("aria-pressed"),
      typed: [
        $<HTMLInputElement>("onboarding.custom.label")!.value,
        $<HTMLInputElement>("onboarding.custom.command")!.value,
      ],
      same: [
        modal(),
        card("custom"),
        modal().querySelector(".onboarding-welcome"),
        $("onboarding.custom.label"),
      ].every((node, index) => node === nodes[index]),
    });
    inBoth(
      view,
      {
        title: "Welcome",
        intro: "Welcome to AgentsCommander! Let's set up your first Coding Agent.",
        name: "Set up your first Coding Agent",
        help:
          "Applies immediately to this app or browser only, even if you cancel. During Preview, " +
          "only the terminal status bar and this dialog are translated. " +
          "You can change this later in Settings.",
        cancel: "Cancel",
        confirm: "Set up Coding Agent",
        selected: "true",
        typed: ["Mine", "mine --go"],
        same: true,
      },
      {
        title: "Te damos la bienvenida",
        intro:
          "¡Te damos la bienvenida a AgentsCommander! " +
          "Configuremos tu primer agente de programación.",
        name: "Configura tu primer agente de programación",
        help:
          "Se aplica de inmediato solo en esta app o navegador, aunque canceles. " +
          "Durante la vista previa, solo se traducen la barra de estado de la terminal " +
          "y este cuadro de diálogo. Puedes cambiarlo después en Settings.",
        cancel: "Cancelar",
        confirm: "Configurar agente de programación",
        selected: "true",
        typed: ["Mine", "mine --go"],
        same: true,
      },
    );
  });

  describe("Every state", () => {
    it("catalog loading", async () => {
      vi.mocked(CodingAgentsAPI.getCatalogReport).mockReturnValue(control<CatalogReport>().promise);
      await open();
      inBoth(() => text("onboarding.catalog.loading"), "Loading catalog…", "Cargando catálogo…");
      expect(select().disabled).toBe(false);
    });

    it("catalog unavailable, then source changed", async () => {
      const unavailable = { code: "unreadable", path: "/cat/agents.json", reason: "bad json" };
      vi.mocked(CodingAgentsAPI.getCatalogReport).mockResolvedValueOnce(
        report({ catalog: [], unavailable }),
      );
      await open();
      const view = () => [
        text("onboarding.catalog.error")?.split("/")[0],
        text("onboarding.catalog.reload"),
      ];
      inBoth(
        view,
        ["Catalog unavailable", "Reload catalog"],
        ["Catálogo no disponible", "Recargar catálogo"],
      );

      vi.mocked(CodingAgentsAPI.getCatalogReport).mockResolvedValue(
        report({ primaryProjectRoot: "/a" }),
      );
      await codingAgentsStore.setPrimaryProject("/b");
      await settle();
      expect(attr("onboarding.catalog.error", "data-ac-state")).toBe("source-changed");
      inBoth(
        view,
        ["Catalog source changed", "Reload catalog"],
        ["Cambió el origen del catálogo", "Recargar catálogo"],
      );
    });

    it("catalog warning and empty catalog", async () => {
      const warnings = [{ code: "skipped", path: "/cat/x.json", reason: "skipped entry" }];
      vi.mocked(CodingAgentsAPI.getCatalogReport).mockResolvedValue(
        report({ catalog: [], warnings }),
      );
      await open();
      const view = () => [
        text("onboarding.catalog.warning.0"),
        text("onboarding.catalog.empty"),
        text("onboarding.catalog.reload"),
      ];
      inBoth(
        view,
        ["/cat/x.jsonskipped entry", "No catalog agents available", "Reload catalog"],
        [
          "/cat/x.jsonskipped entry",
          "No hay agentes disponibles en el catálogo",
          "Recargar catálogo",
        ],
      );
    });

    it("cards, statuses, support levels, tooltips and Custom Agent", async () => {
      await open();
      const chips = (key: string) => [
        text(`onboarding.agentPreset.${key}.status`),
        text(`onboarding.agentPreset.${key}.tested`),
        attr(`onboarding.agentPreset.${key}.tested`, "title"),
      ];
      const cardView = (key: string) => [
        card(key).querySelector(".onboarding-card-icon")?.textContent,
        card(key).querySelector(".onboarding-card-name")?.textContent,
        text(`onboarding.agentVendor.${key}`),
        card(key).getAttribute("aria-label"),
      ];
      inBoth(
        () => [chips("codex"), chips("gem"), chips("helper"), chips("custom")],
        [
          [
            "Not installed",
            "AC Support: Stable",
            "This Coding Agent is well supported in AgentsCommander. If you still run into an " +
              "issue, please report it to the AgentsCommander project. Thank you!",
          ],
          [
            "Not installed",
            "AC Support: Beta",
            "Support for this Coding Agent in AgentsCommander is in beta. " +
              "Most things should work; " +
              "please report any issue you find to the AgentsCommander project. Thank you!",
          ],
          [
            "Installed",
            "AC Support: Experimental",
            "Support for this Coding Agent in AgentsCommander is still experimental. " +
              "If something " +
              "does not work well here (blocking menus, etc.), please report it to the " +
              "AgentsCommander project. Thank you!",
          ],
          ["Not needed", null, null],
        ],
        [
          [
            "No instalado",
            "Soporte de AC: Estable",
            "AgentsCommander ofrece buena compatibilidad con este agente de programación. " +
              "Si aun así tienes un problema, infórmalo al proyecto AgentsCommander. ¡Gracias!",
          ],
          [
            "No instalado",
            "Soporte de AC: Beta",
            "La compatibilidad de AgentsCommander con este agente de programación está en beta. " +
              "Casi todo debería funcionar; informa cualquier problema que encuentres al " +
              "proyecto AgentsCommander. ¡Gracias!",
          ],
          [
            "Instalado",
            "Soporte de AC: Experimental",
            "La compatibilidad de AgentsCommander con este agente de programación aún es " +
              "experimental. Si algo no funciona bien aquí (menús que bloquean, etc.), " +
              "infórmalo al proyecto AgentsCommander. ¡Gracias!",
          ],
          ["No hace falta", null, null],
        ],
      );
      inBoth(
        () => [cardView("helper"), cardView("codex"), cardView("custom")],
        [
          ["H", "Helper", "Terminal helper", "Select Helper, Installed, AC Support: Experimental"],
          ["C", "Codex", "by OpenAI", "Select Codex, Not installed, AC Support: Stable"],
          [
            "C",
            "Custom Agent",
            "Configure your own Coding Agent",
            "Select Custom Agent, Not needed",
          ],
        ],
        [
          [
            "H",
            "Helper",
            "Terminal helper",
            "Seleccionar Helper, Instalado, Soporte de AC: Experimental",
          ],
          ["C", "Codex", "de OpenAI", "Seleccionar Codex, No instalado, Soporte de AC: Estable"],
          [
            "A",
            "Agente personalizado",
            "Configura tu propio agente de programación",
            "Seleccionar Agente personalizado, No hace falta",
          ],
        ],
      );

      card("custom").click();
      await settle();
      const fields = () => [
        ...Array.from(modal().querySelectorAll(".onboarding-field-label"), (el) => el.textContent),
        $<HTMLInputElement>("onboarding.custom.label")!.placeholder,
        $<HTMLInputElement>("onboarding.custom.command")!.placeholder,
      ];
      inBoth(
        fields,
        ["Agent name", "Command", "My Agent", "my-agent --flag"],
        ["Nombre del agente", "Comando", "Mi agente", "my-agent --flag"],
      );
    });

    it("saving and done", async () => {
      const save = control<void>();
      vi.mocked(SettingsAPI.update).mockReturnValue(save.promise);
      await open();
      card("codex").click();
      await settle();
      $("onboarding.confirm")!.click();
      await settle();
      inBoth(() => text("onboarding.confirm"), "Setting up...", "Configurando...");
      expect(select().disabled).toBe(false);

      save.resolve();
      await settle();
      expect(select()).toBeNull();
      const done = () => [text("onboarding.done")?.replace("✓", ""), text("onboarding.done.close")];
      const en = [
        "Codex configured!You can add more Coding Agents later in Settings.",
        "Get started",
      ];
      expect(done()).toEqual(en);
      setLanguage("es");
      expect(done()).toEqual([
        "Codex: ¡configuración lista!" +
          "Puedes agregar más agentes de programación después en Settings.",
        "Comenzar",
      ]);
      setLanguage("en");
      expect(done()).toEqual(en);
    });
  });

  describe("Install", () => {
    beforeEach(() => setSettings({ codingAgentInstallEnabled: true }));

    const row = (name: string) => `onboarding.agentPreset.codex.${name}`;
    const controls = () => [
      text(row("install")),
      attr(row("install"), "aria-label"),
      attr(row("copy"), "title"),
      attr(row("copy"), "aria-label"),
    ];
    const EN = ["Install", "Install Codex", "Copy", "Copy the install command for Codex"];
    const ES = [
      "Instalar",
      "Instalar Codex",
      "Copiar",
      "Copiar el comando de instalación de Codex",
    ];

    it("pending, idle, installing, then failed with output shown and hidden", async () => {
      const listener = control<() => void>();
      let finish!: Handler;
      vi.mocked(onCodingAgentInstallFinished).mockImplementation((handler) => {
        finish = handler;
        return listener.promise;
      });
      vi.mocked(CodingAgentsAPI.install).mockReturnValue(control<void>().promise);
      await open();
      expect(attr(row("install"), "data-ac-state")).toBe("pending");
      inBoth(controls, EN, ES);

      listener.resolve(() => {});
      await settle();
      expect(attr(row("install"), "data-ac-state")).toBe("idle");
      inBoth(controls, EN, ES);

      $(row("install"))!.click();
      await settle();
      expect(attr(row("install"), "data-ac-state")).toBe("installing");
      inBoth(() => text(row("install")), "Installing...", "Instalando...");

      finish({
        key: "codex",
        command: CODEX_INSTALL,
        ok: false,
        detail: "exit code 3",
        exitCode: 3,
        stdout: "",
        stderr: "npm ERR! <b>denied</b>",
      });
      await settle();
      const failure = () => [
        text(row("installFailed")),
        text(row("outputToggle")),
        attr(row("outputToggle"), "aria-label"),
        attr(row("output"), "aria-label"),
        text(row("output")),
      ];
      inBoth(
        failure,
        ["Install failed.", "Show output", "Show the install output for Codex", null, null],
        [
          "Falló la instalación.",
          "Mostrar salida",
          "Mostrar la salida de la instalación de Codex",
          null,
          null,
        ],
      );
      $(row("outputToggle"))!.click();
      const output = `$ ${CODEX_INSTALL}\nnpm ERR! <b>denied</b>\nexit code: 3 (exit code 3)`;
      inBoth(
        failure,
        [
          "Install failed.",
          "Hide output",
          "Hide the install output for Codex",
          "Install output for Codex",
          output,
        ],
        [
          "Falló la instalación.",
          "Ocultar salida",
          "Ocultar la salida de la instalación de Codex",
          "Salida de la instalación de Codex",
          output,
        ],
      );
      expect(attr(row("outputToggle"), "aria-expanded")).toBe("true");
      expect(CodingAgentsAPI.install).toHaveBeenCalledTimes(1);
    });

    it("failed to start", async () => {
      vi.spyOn(console, "error").mockImplementation(() => {});
      vi.mocked(CodingAgentsAPI.install).mockRejectedValue(new Error("refused"));
      await open();
      $(row("install"))!.click();
      await settle();
      inBoth(
        () => text(row("installFailed")),
        "Install failed; see the app log.",
        "Falló la instalación; consulta el registro de la app.",
      );
      expect(CodingAgentsAPI.install).toHaveBeenCalledTimes(1);
    });

    it("blocked", async () => {
      vi.spyOn(console, "error").mockImplementation(() => {});
      vi.mocked(onCodingAgentInstallFinished).mockRejectedValue(new Error("no listener"));
      await open();
      expect(attr(row("install"), "data-ac-state")).toBe("blocked");
      inBoth(
        () => text(row("installFailed")),
        "Install is unavailable; see the app log.",
        "No se puede instalar; consulta el registro de la app.",
      );
      expect(CodingAgentsAPI.install).not.toHaveBeenCalled();
    });

    it("copy and its toast", async () => {
      const writeText = vi.fn(() => Promise.resolve());
      Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
      await open();
      $(row("copy"))!.click();
      await settle();
      expect(writeText).toHaveBeenCalledWith(CODEX_INSTALL);
      expect(document.querySelector(".toast-item__message")?.textContent).toBe("Command copied");
      choose(select(), "es");
      $(row("copy"))!.click();
      await settle();
      expect(document.querySelector(".toast-item__message")?.textContent).toBe("Comando copiado");
    });
  });

  it("Unchanged text", async () => {
    setSettings({ codingAgentInstallEnabled: true });
    const warnings = [{ code: "skipped", path: "C:/cat/x.json", reason: "skipped entry" }];
    vi.mocked(CodingAgentsAPI.getCatalogReport).mockResolvedValue(report({ warnings }));
    let finish!: Handler;
    vi.mocked(onCodingAgentInstallFinished).mockImplementation((handler) => {
      finish = handler;
      return Promise.resolve(() => {});
    });
    setLanguage("es");
    await open();
    finish({
      key: "codex",
      command: CODEX_INSTALL,
      ok: false,
      detail: "timed out",
      exitCode: null,
      stdout: "added 0 packages",
      stderr: "",
    });
    await settle();
    $("onboarding.agentPreset.codex.outputToggle")!.click();
    card("custom").click();
    await settle();
    expect([
      card("codex").querySelector(".onboarding-card-name")?.textContent,
      text("onboarding.agentVendor.codex"),
      text("onboarding.agentVendor.helper"),
      text("onboarding.agentPreset.codex.installCommand"),
      $<HTMLInputElement>("onboarding.custom.command")!.placeholder,
      text("onboarding.catalog.warning.0.path"),
      text("onboarding.catalog.warning.0.reason"),
      text("onboarding.agentPreset.codex.output"),
    ]).toEqual([
      "Codex",
      "de OpenAI",
      "Terminal helper",
      CODEX_INSTALL,
      "my-agent --flag",
      "C:/cat/x.json",
      "skipped entry",
      `$ ${CODEX_INSTALL}\nadded 0 packages\nexit code: n/a (timed out)`,
    ]);
  });

  it("lang", async () => {
    setSettings({ codingAgentInstallEnabled: true });
    const writeText = vi.fn(() => Promise.resolve());
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    const warnings = [{ code: "skipped", path: "/cat/x.json", reason: "skipped entry" }];
    vi.mocked(CodingAgentsAPI.getCatalogReport).mockResolvedValue(report({ warnings }));
    let finish!: Handler;
    vi.mocked(onCodingAgentInstallFinished).mockImplementation((handler) => {
      finish = handler;
      return Promise.resolve(() => {});
    });
    await open();
    finish({
      key: "codex",
      command: CODEX_INSTALL,
      ok: false,
      detail: "exit code 1",
      exitCode: 1,
      stdout: "out",
      stderr: "",
    });
    await settle();
    $("onboarding.agentPreset.codex.outputToggle")!.click();
    card("custom").click();
    await settle();
    const name = () => $<HTMLInputElement>("onboarding.custom.label")!;
    const pre = () => $("onboarding.agentPreset.codex.output")!;
    const langs = () => ({
      modal: modal().getAttribute("lang"),
      label: select().labels?.[0]?.getAttribute("lang"),
      options: Array.from(select().options, (option) => option.lang),
      codexName: card("codex").querySelector(".onboarding-card-name")!.getAttribute("lang"),
      customName: card("custom").querySelector(".onboarding-card-name")!.getAttribute("lang"),
      vendor: attr("onboarding.agentVendor.codex", "lang"),
      raw: attr("onboarding.agentVendor.helper", "lang"),
      customDescription: attr("onboarding.agentVendor.custom", "lang"),
      installCommand: attr("onboarding.agentPreset.codex.installCommand", "lang"),
      path: attr("onboarding.catalog.warning.0.path", "lang"),
      reason: attr("onboarding.catalog.warning.0.reason", "lang"),
      pre: pre().getAttribute("lang"),
      output: Array.from(pre().children, (el) => [el.tagName, el.getAttribute("lang")]),
      command: attr("onboarding.custom.command", "lang"),
      nameInput: name().lang,
      html: document.documentElement.lang,
    });
    const fixed = {
      label: "en",
      options: ["en", "es"],
      codexName: "",
      customName: null,
      vendor: null,
      raw: "",
      customDescription: null,
      installCommand: "",
      path: "",
      reason: "en",
      pre: null,
      output: [["SPAN", ""]],
      command: "",
      html: "en",
    };
    inBoth(
      langs,
      { ...fixed, modal: "en", nameInput: "en" },
      { ...fixed, modal: "es", nameInput: "es" },
    );
    type("onboarding.custom.label", "Mine");
    type("onboarding.custom.command", "mine --go");
    inBoth(
      langs,
      { ...fixed, modal: "en", nameInput: "" },
      { ...fixed, modal: "es", nameInput: "" },
    );

    const toast = () => {
      const span = document.querySelector(".toast-item__message")!;
      return [span.textContent, span.getAttribute("lang")];
    };
    $("onboarding.agentPreset.codex.copy")!.click();
    await settle();
    expect(toast()).toEqual(["Command copied", "en"]);
    choose(select(), "es");
    expect(toast()).toEqual(["Command copied", "en"]);
    $("onboarding.agentPreset.codex.copy")!.click();
    await settle();
    expect(document.querySelectorAll(".toast-item__message")).toHaveLength(1);
    expect(toast()).toEqual(["Comando copiado", "es"]);
    toastStore.info("Other");
    expect(document.querySelectorAll(".toast-item__message")[1]?.hasAttribute("lang")).toBe(false);

    $("onboarding.confirm")!.click();
    await settle();
    const configured = $("onboarding.done")!.querySelector("strong")!;
    expect([configured.textContent, configured.getAttribute("lang")]).toEqual(["Mine", ""]);
    expect(document.documentElement.lang).toBe("en");
  });

  describe("Help and error", () => {
    const described = () =>
      (select().getAttribute("aria-describedby") ?? "")
        .split(" ")
        .map((id) => document.getElementById(id)?.textContent);
    const HELP_ES =
      "Se aplica de inmediato solo en esta app o navegador, aunque canceles. " +
      "Durante la vista previa, solo se traducen la barra de estado de la terminal " +
      "y este cuadro de diálogo. Puedes cambiarlo después en Settings.";

    it("names the select and describes it with the help", async () => {
      await open();
      expect(select().labels?.[0]?.textContent).toBe("Language (Preview)");
      inBoth(
        described,
        [
          "Applies immediately to this app or browser only, even if you cancel. During Preview, " +
            "only the terminal status bar and this dialog are translated. " +
            "You can change this later in Settings.",
        ],
        [HELP_ES],
      );
    });

    it.each<[Lang, Lang, string, string]>([
      [
        "en",
        "es",
        "Could not save the language. The previous language is still active.",
        "Applies immediately to this app or browser only, even if you cancel. During Preview, " +
          "only the terminal status bar and this dialog are translated. " +
          "You can change this later in Settings.",
      ],
      ["es", "en", "No se pudo guardar el idioma. El idioma anterior sigue activo.", HELP_ES],
    ])(
      "a failed save from %s keeps it, shows the error, and a retry clears it",
      async (from, to, error, help) => {
        setLanguage(from);
        vi.spyOn(console, "error").mockImplementation(() => {});
        await open();
        const failing = failStorage();
        choose(select(), to);
        expect([language(), select().value]).toEqual([from, from]);
        expect(described()).toEqual([help, error]);
        expect(text("onboarding.language.error")).toBe(error);

        failing.mockRestore();
        choose(select(), to);
        expect([language(), select().value, localStorage.getItem(STORAGE_KEY)]).toEqual([
          to,
          to,
          to,
        ]);
        expect($("onboarding.language.error")).toBeNull();
        expect(described()).toHaveLength(1);
      },
    );
  });

  it("Focus at the selector", async () => {
    await open();
    const cancel = $("onboarding.cancel")!;
    expect($<HTMLButtonElement>("onboarding.confirm")!.disabled).toBe(true);
    cancel.focus();
    expect(key(cancel, "Tab")).toBe(true);
    expect(document.activeElement).toBe(select());
    expect(key(select(), "Tab", true)).toBe(true);
    expect(document.activeElement).toBe(cancel);
  });

  it.each([
    ["Tab", false, () => select()],
    ["Shift+Tab", true, () => $("onboarding.cancel")],
  ] as const)("Focus at the start: %s from the overlay", async (_name, shift, target) => {
    await open();
    expect(document.activeElement).toBe(overlay());
    expect(key(overlay(), "Tab", shift)).toBe(true);
    expect(document.activeElement).toBe(target());
  });

  describe("Close and reopen", () => {
    async function reopenShowsSpanish(onClose: () => void) {
      expect(onClose).toHaveBeenCalledTimes(1);
      expect([language(), localStorage.getItem(STORAGE_KEY)]).toEqual(["es", "es"]);
      disposers.forEach((dispose) => dispose());
      disposers = [];
      await open();
      expect(modal().querySelector(".agent-modal-title")?.textContent).toBe(
        "Te damos la bienvenida",
      );
      expect(select().value).toBe("es");
    }

    it.each([
      ["Cancel", () => $("onboarding.cancel")!.click()],
      ["Escape on the overlay", () => key(overlay(), "Escape")],
    ])("%s", async (_name, close) => {
      const { onClose } = await open();
      choose(select(), "es");
      close();
      await settle();
      expect(SettingsAPI.update).toHaveBeenCalledWith(
        expect.objectContaining({ onboardingDismissed: true }),
      );
      await reopenShowsSpanish(onClose);
    });

    it("a failed dismissal save", async () => {
      vi.mocked(SettingsAPI.update).mockRejectedValue(new Error("disk full"));
      const { onClose } = await open();
      choose(select(), "es");
      $("onboarding.cancel")!.click();
      await settle();
      await reopenShowsSpanish(onClose);
    });

    it("a failed agent save, then Get started", async () => {
      vi.spyOn(console, "error").mockImplementation(() => {});
      vi.mocked(SettingsAPI.update).mockRejectedValueOnce(new Error("disk full"));
      const { onClose } = await open();
      choose(select(), "es");
      card("codex").click();
      await settle();
      $("onboarding.confirm")!.click();
      await settle();
      expect(attr("onboarding.modal", "data-ac-state")).toBe("selecting");
      expect([language(), select().value]).toEqual(["es", "es"]);
      expect(onClose).not.toHaveBeenCalled();

      $("onboarding.confirm")!.click();
      await settle();
      expect(attr("onboarding.modal", "data-ac-state")).toBe("done");
      $("onboarding.done.close")!.click();
      await reopenShowsSpanish(onClose);
    });
  });

  it("Both selectors", async () => {
    await open(() => <LanguageSetting />);
    const settings = $<HTMLSelectElement>("settings.general.language")!;
    const values = () => [select().value, settings.value, select().getAttribute("data-ac-state")];
    choose(settings, "es");
    expect(values()).toEqual(["es", "es", "es"]);
    expect(modal().querySelector(".agent-modal-title")?.textContent).toBe("Te damos la bienvenida");
    choose(select(), "en");
    expect(values()).toEqual(["en", "en", "en"]);
    setLanguage("es");
    expect(values()).toEqual(["es", "es", "es"]);

    vi.spyOn(console, "error").mockImplementation(() => {});
    failStorage();
    choose(select(), "en");
    expect($("onboarding.language.error")).not.toBeNull();
    expect($("settings.general.language.error")).toBeNull();

    const ids = Array.from(document.querySelectorAll("[id]"), (el) => el.id);
    expect(ids.length).toBeGreaterThan(0);
    expect(new Set(ids).size).toBe(ids.length);
  });
});
