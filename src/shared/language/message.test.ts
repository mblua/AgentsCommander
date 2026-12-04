import { describe, expect, it } from "vitest";
import { message } from "../language";
import type { Message, Translations } from "./catalog";
import {
  ENGLISH,
  TRANSLATIONS,
  formatMessage,
  resolveMessage,
  type LanguageCode,
  type MessageKey,
  type MessageValues,
} from "./message";
import { statusBar as enStatusBar } from "./en/statusBar";
import { welcome as enWelcome } from "./en/welcome";
import { statusBar as esStatusBar } from "./es/statusBar";
import { welcome as esWelcome } from "./es/welcome";

type Catalog = Readonly<Record<string, Message>>;

const PENDING: Record<keyof typeof TRANSLATIONS, readonly string[]> = { es: [] };

function variables(text: string): string {
  const names = [...text.matchAll(/\{(\w+)\}/g)].map((match) => match[1]);
  return [...new Set(names)].sort().join(",");
}

function textForms(text: Message): [form: string, text: string][] {
  return typeof text === "string" ? [["text", text]] : Object.entries(text);
}

/** Compares by structure, so key order does not matter. */
function sameMessage(left: Message, right: Message): boolean {
  if (typeof left === "string" || typeof right === "string") return left === right;
  const sorted = (text: Message) => textForms(text).sort(([a], [b]) => (a < b ? -1 : 1));
  return JSON.stringify(sorted(left)) === JSON.stringify(sorted(right));
}

function textProblems(
  label: string,
  text: Message,
  code: string,
  expectedVariables: string,
): string[] {
  const problems: string[] = [];
  if (typeof text !== "string") {
    for (const form of new Intl.PluralRules(code).resolvedOptions().pluralCategories) {
      if (!Object.hasOwn(text, form)) problems.push(`${label}: missing plural form ${form}`);
    }
  }
  for (const [form, value] of textForms(text)) {
    if (variables(value) !== expectedVariables) {
      problems.push(`${label}: variables differ in ${form}`);
    }
  }
  return problems;
}

function catalogProblems(
  english: Catalog,
  translations: Translations<string>,
  code: string,
  pending: readonly string[],
): string[] {
  const problems: string[] = [];
  for (const [key, source] of Object.entries(english)) {
    const expected = variables(typeof source === "string" ? source : source.other);
    problems.push(...textProblems(`en ${key}`, source, "en", expected));

    const translation = Object.hasOwn(translations, key) ? translations[key] : undefined;
    const label = `${code} ${key}`;
    if (!translation) {
      if (!pending.includes(key)) problems.push(`${label}: missing translation`);
      continue;
    }
    if (!sameMessage(translation.source, source)) problems.push(`${label}: outdated source`);
    if (typeof translation.text !== typeof source) {
      problems.push(`${label}: plain or plural type differs`);
    }
    problems.push(...textProblems(label, translation.text, code, expected));
  }
  for (const key of Object.keys(translations)) {
    if (!Object.hasOwn(english, key)) problems.push(`${code} ${key}: unknown translation key`);
  }
  for (const key of pending) {
    if (!Object.hasOwn(english, key)) problems.push(`${code} ${key}: unknown pending key`);
    else if (Object.hasOwn(translations, key)) {
      problems.push(`${code} ${key}: translated pending key`);
    }
  }
  return problems;
}

const shortcutEnglish = "Record ({shortcut})";
const countEnglish = { one: "{count} item", other: "{count} items" };
const countSpanish = {
  one: "{count} elemento",
  many: "{count} de elementos",
  other: "{count} elementos",
};
const english: Catalog = { shortcut: shortcutEnglish, count: countEnglish };
const spanish = {
  shortcut: { source: shortcutEnglish, text: "Grabar ({shortcut})" },
  count: { source: { ...countEnglish }, text: countSpanish },
};

describe("catalog checks", () => {
  it.each(Object.entries(TRANSLATIONS))("the real %s catalog has no problems", (code, catalog) => {
    expect(
      catalogProblems(ENGLISH, catalog, code, PENDING[code as keyof typeof TRANSLATIONS]),
    ).toEqual([]);
  });

  it("accepts the valid fixture", () => {
    expect(catalogProblems(english, spanish, "es", [])).toEqual([]);
  });

  it("finds a missing translation unless it is pending", () => {
    const missing = { count: spanish.count };
    expect(catalogProblems(english, missing, "es", [])).toEqual([
      "es shortcut: missing translation",
    ]);
    expect(catalogProblems(english, missing, "es", ["shortcut"])).toEqual([]);
  });

  it("finds each stale pending entry", () => {
    expect(catalogProblems(english, spanish, "es", ["shortcut", "toString"])).toEqual([
      "es shortcut: translated pending key",
      "es toString: unknown pending key",
    ]);
  });

  it("finds an unknown translation key", () => {
    const extra = { ...spanish, extra: { source: "Extra", text: "Extra" } };
    expect(catalogProblems(english, extra, "es", [])).toEqual([
      "es extra: unknown translation key",
    ]);
  });

  it("finds a renamed variable", () => {
    const renamed = { ...spanish, shortcut: { ...spanish.shortcut, text: "Grabar ({atajo})" } };
    expect(catalogProblems(english, renamed, "es", [])).toEqual([
      "es shortcut: variables differ in text",
    ]);
  });

  it("finds a variable dropped from one plural form only", () => {
    const text = { ...countSpanish, many: "muchos elementos" };
    const dropped = { ...spanish, count: { ...spanish.count, text } };
    expect(catalogProblems(english, dropped, "es", [])).toEqual([
      "es count: variables differ in many",
    ]);
  });

  it("finds a variable dropped from one English plural form only", () => {
    const source = { one: "One item", other: countEnglish.other };
    const translations = { ...spanish, count: { ...spanish.count, source } };
    expect(catalogProblems({ ...english, count: source }, translations, "es", [])).toEqual([
      "en count: variables differ in one",
    ]);
  });

  it("finds a missing Spanish plural form", () => {
    const text = { one: countSpanish.one, other: countSpanish.other };
    const missing = { ...spanish, count: { ...spanish.count, text } };
    expect(catalogProblems(english, missing, "es", [])).toEqual([
      "es count: missing plural form many",
    ]);
  });

  it("finds a missing English plural form", () => {
    const source = { other: countEnglish.other };
    const translations = { ...spanish, count: { ...spanish.count, source } };
    expect(catalogProblems({ ...english, count: source }, translations, "es", [])).toEqual([
      "en count: missing plural form one",
    ]);
  });

  it("finds a plural replaced with a string", () => {
    const plain = { ...spanish, count: { ...spanish.count, text: "{count} elementos" } };
    expect(catalogProblems(english, plain, "es", [])).toEqual([
      "es count: plain or plural type differs",
    ]);
  });

  it("finds an outdated plain source until that source is updated", () => {
    const changed = { ...english, shortcut: "Start recording ({shortcut})" };
    expect(catalogProblems(changed, spanish, "es", [])).toEqual(["es shortcut: outdated source"]);
    const updated = {
      ...spanish,
      shortcut: { ...spanish.shortcut, source: "Start recording ({shortcut})" },
    };
    expect(catalogProblems(changed, updated, "es", [])).toEqual([]);
  });

  it("finds one outdated plural form until that source is updated", () => {
    const changed = { ...english, count: { ...countEnglish, one: "{count} single item" } };
    expect(catalogProblems(changed, spanish, "es", [])).toEqual(["es count: outdated source"]);
    const source = { ...countEnglish, one: "{count} single item" };
    const updated = { ...spanish, count: { ...spanish.count, source } };
    expect(catalogProblems(changed, updated, "es", [])).toEqual([]);
  });

  it("ignores key order when it compares sources", () => {
    const source = { other: countEnglish.other, one: countEnglish.one };
    const reordered = { ...spanish, count: { ...spanish.count, source } };
    expect(catalogProblems(english, reordered, "es", [])).toEqual([]);
  });
});

type Expected = [key: MessageKey, values: MessageValues, en: string, es: string];

const EXACT: Expected[] = [
  ["statusBar.detached", {}, "DETACHED", "SEPARADA"],
  [
    "statusBar.voiceDisabled",
    {},
    "Enable voice-to-text in Settings and set a Gemini API key to use this.",
    "Activa la conversión de voz a texto en Settings y configura " +
      "una clave de API de Gemini para usar esta función.",
  ],
  ["statusBar.releaseToStop", {}, "Release to stop", "Suelta para detener"],
  ["statusBar.transcribing", {}, "Transcribing...", "Transcribiendo..."],
  [
    "statusBar.holdToRecord",
    { shortcut: "Ctrl+R" },
    "Hold to record (Ctrl+R)",
    "Mantén presionado para grabar (Ctrl+R)",
  ],
  ["statusBar.cancelRecording", {}, "Cancel recording", "Cancelar grabación"],
  ["statusBar.watcherActivity", {}, "Watcher activity", "Actividad de los Watchers"],
  [
    "statusBar.clearInput",
    { shortcut: "Ctrl+L" },
    "Clear agent input (Ctrl+L)",
    "Borrar la entrada del agente (Ctrl+L)",
  ],
  [
    "statusBar.holdDelivery",
    {},
    "Hold message delivery to this session",
    "Retener la entrega de mensajes a esta sesión",
  ],
  [
    "statusBar.holdDeliveryCount",
    { count: 0 },
    "Hold message delivery to this session (0 held)",
    "Retener la entrega de mensajes a esta sesión (0 retenidos)",
  ],
  [
    "statusBar.holdDeliveryCount",
    { count: 1 },
    "Hold message delivery to this session (1 held)",
    "Retener la entrega de mensajes a esta sesión (1 retenido)",
  ],
  [
    "statusBar.holdDeliveryCount",
    { count: 2 },
    "Hold message delivery to this session (2 held)",
    "Retener la entrega de mensajes a esta sesión (2 retenidos)",
  ],
  [
    "statusBar.releaseDeliveryCount",
    { count: 0 },
    "Release held messages and resume delivery (0 held)",
    "Liberar los mensajes retenidos y reanudar la entrega (0 retenidos)",
  ],
  [
    "statusBar.releaseDeliveryCount",
    { count: 1 },
    "Release held messages and resume delivery (1 held)",
    "Liberar los mensajes retenidos y reanudar la entrega (1 retenido)",
  ],
  [
    "statusBar.releaseDeliveryCount",
    { count: 2 },
    "Release held messages and resume delivery (2 held)",
    "Liberar los mensajes retenidos y reanudar la entrega (2 retenidos)",
  ],  ["welcome.title", {}, "Welcome", "Te damos la bienvenida"],
  [
    "welcome.intro",
    {},
    "Welcome to AgentsCommander! Let's set up your first Coding Agent.",
    "¡Te damos la bienvenida a AgentsCommander! Configuremos tu primer agente de " +
      "programación.",
  ],
  [
    "welcome.dialogLabel",
    {},
    "Set up your first Coding Agent",
    "Configura tu primer agente de programación",
  ],
  ["welcome.loadingCatalog", {}, "Loading catalog…", "Cargando catálogo…"],
  ["welcome.sourceChanged", {}, "Catalog source changed", "Cambió el origen del catálogo"],
  ["welcome.catalogUnavailable", {}, "Catalog unavailable", "Catálogo no disponible"],
  ["welcome.reloadCatalog", {}, "Reload catalog", "Recargar catálogo"],
  [
    "welcome.catalogEmpty",
    {},
    "No catalog agents available",
    "No hay agentes disponibles en el catálogo",
  ],
  ["welcome.customAgent", {}, "Custom Agent", "Agente personalizado"],
  [
    "welcome.customDescription",
    {},
    "Configure your own Coding Agent",
    "Configura tu propio agente de programación",
  ],
  ["welcome.vendor", {vendor: "OpenAI"}, "by OpenAI", "de OpenAI"],
  ["welcome.installed", {}, "Installed", "Instalado"],
  ["welcome.notInstalled", {}, "Not installed", "No instalado"],
  ["welcome.notNeeded", {}, "Not needed", "No hace falta"],
  ["welcome.supportLow", {}, "AC Support: Experimental", "Soporte de AC: Experimental"],
  ["welcome.supportMedium", {}, "AC Support: Beta", "Soporte de AC: Beta"],
  ["welcome.supportHigh", {}, "AC Support: Stable", "Soporte de AC: Estable"],
  [
    "welcome.supportHelpLow",
    {},
    "Support for this Coding Agent in AgentsCommander is still experimental. If something " +
      "does not work well here (blocking menus, etc.), please report it to the " +
      "AgentsCommander project. Thank you!",
    "La compatibilidad de AgentsCommander con este agente de programación aún es " +
      "experimental. Si algo no funciona bien aquí (menús que bloquean, etc.), infórmalo al " +
      "proyecto AgentsCommander. ¡Gracias!",
  ],
  [
    "welcome.supportHelpMedium",
    {},
    "Support for this Coding Agent in AgentsCommander is in beta. Most things should " +
      "work; please report any issue you find to the AgentsCommander project. Thank you!",
    "La compatibilidad de AgentsCommander con este agente de programación está en beta. " +
      "Casi todo debería funcionar; informa cualquier problema que encuentres al proyecto " +
      "AgentsCommander. ¡Gracias!",
  ],
  [
    "welcome.supportHelpHigh",
    {},
    "This Coding Agent is well supported in AgentsCommander. If you still run into an " +
      "issue, please report it to the AgentsCommander project. Thank you!",
    "AgentsCommander ofrece buena compatibilidad con este agente de programación. Si aun " +
      "así tienes un problema, infórmalo al proyecto AgentsCommander. ¡Gracias!",
  ],
  [
    "welcome.selectAgent",
    {agent: "Codex", status: "Ready"},
    "Select Codex, Ready",
    "Seleccionar Codex, Ready",
  ],
  [
    "welcome.selectAgentSupport",
    {agent: "Codex", status: "Ready", support: "Tested"},
    "Select Codex, Ready, Tested",
    "Seleccionar Codex, Ready, Tested",
  ],
  ["welcome.copy", {}, "Copy", "Copiar"],
  [
    "welcome.copyCommand",
    {agent: "Codex"},
    "Copy the install command for Codex",
    "Copiar el comando de instalación de Codex",
  ],
  ["welcome.commandCopied", {}, "Command copied", "Comando copiado"],
  ["welcome.install", {}, "Install", "Instalar"],
  ["welcome.installing", {}, "Installing...", "Instalando..."],
  ["welcome.installAgent", {agent: "Codex"}, "Install Codex", "Instalar Codex"],
  [
    "welcome.installUnavailable",
    {},
    "Install is unavailable; see the app log.",
    "No se puede instalar; consulta el registro de la app.",
  ],
  ["welcome.installFailed", {}, "Install failed.", "Falló la instalación."],
  [
    "welcome.installFailedLog",
    {},
    "Install failed; see the app log.",
    "Falló la instalación; consulta el registro de la app.",
  ],
  ["welcome.showOutput", {}, "Show output", "Mostrar salida"],
  ["welcome.hideOutput", {}, "Hide output", "Ocultar salida"],
  [
    "welcome.showAgentOutput",
    {agent: "Codex"},
    "Show the install output for Codex",
    "Mostrar la salida de la instalación de Codex",
  ],
  [
    "welcome.hideAgentOutput",
    {agent: "Codex"},
    "Hide the install output for Codex",
    "Ocultar la salida de la instalación de Codex",
  ],
  [
    "welcome.agentOutput",
    {agent: "Codex"},
    "Install output for Codex",
    "Salida de la instalación de Codex",
  ],
  ["welcome.agentName", {}, "Agent name", "Nombre del agente"],
  ["welcome.agentPlaceholder", {}, "My Agent", "Mi agente"],
  ["welcome.command", {}, "Command", "Comando"],
  ["welcome.cancel", {}, "Cancel", "Cancelar"],
  ["welcome.setUp", {}, "Set up Coding Agent", "Configurar agente de programación"],
  ["welcome.settingUp", {}, "Setting up...", "Configurando..."],
  ["welcome.configured", {}, " configured!", ": ¡configuración lista!"],
  [
    "welcome.moreLater",
    {},
    "You can add more Coding Agents later in Settings.",
    "Puedes agregar más agentes de programación después en Settings.",
  ],
  ["welcome.getStarted", {}, "Get started", "Comenzar"],
  [
    "welcome.languageHelp",
    {},
    "Applies immediately to this app or browser only, even if you cancel. During Preview, " +
      "only the terminal status bar and this dialog are translated. You can change this " +
      "later in Settings.",
    "Se aplica de inmediato solo en esta app o navegador, aunque canceles. Durante la " +
      "vista previa, solo se traducen la barra de estado de la terminal y este cuadro de " +
      "diálogo. Puedes cambiarlo después en Settings.",
  ],
  [
    "welcome.languageError",
    {},
    "Could not save the language. The previous language is still active.",
    "No se pudo guardar el idioma. El idioma anterior sigue activo.",
  ],

];

describe("messages", () => {
  it("covers exactly the 58 messages", () => {
    const keys = [...new Set(EXACT.map(([key]) => key))];
    expect(keys).toHaveLength(58);
    expect(keys.sort()).toEqual(Object.keys(ENGLISH).sort());
  });

  it("combines the catalogs without a duplicate key", () => {
    expect(Object.keys(ENGLISH)).toHaveLength(
      Object.keys(enStatusBar).length + Object.keys(enWelcome).length,
    );
    expect(Object.keys(TRANSLATIONS.es)).toHaveLength(
      Object.keys(esStatusBar).length + Object.keys(esWelcome).length,
    );
  });

  it.each(EXACT)("%s %o has the exact text in both languages", (key, values, en, es) => {
    expect(resolveMessage(key, "en", values)).toBe(en);
    expect(resolveMessage(key, "es", values)).toBe(es);
  });

  it("uses plain digits and the Spanish many form at 1,000,000", () => {
    expect(resolveMessage("statusBar.holdDeliveryCount", "es", { count: 1_000_000 })).toBe(
      "Retener la entrega de mensajes a esta sesión (1000000 retenidos)",
    );
    expect(resolveMessage("statusBar.releaseDeliveryCount", "es", { count: 1_000_000 })).toBe(
      "Liberar los mensajes retenidos y reanudar la entrega (1000000 retenidos)",
    );
    expect(TRANSLATIONS.es["statusBar.holdDeliveryCount"].text.many).toBe(
      "Retener la entrega de mensajes a esta sesión ({count} retenidos)",
    );
    expect(TRANSLATIONS.es["statusBar.releaseDeliveryCount"].text.many).toBe(
      "Liberar los mensajes retenidos y reanudar la entrega ({count} retenidos)",
    );
  });

  it.each<[LanguageCode, number, string]>([
    ["en", 0, "other"],
    ["en", 1, "one"],
    ["en", 2, "other"],
    ["es", 0, "other"],
    ["es", 1, "one"],
    ["es", 2, "other"],
    ["es", 1_000_000, "many"],
  ])("plural choice: %s %i uses %s", (code, count, form) => {
    const text = { one: "one", many: "many", other: "other" };
    expect(formatMessage(text, code, { count })).toBe(form);
  });

  it("falls back to English for one missing key only", () => {
    const { "statusBar.detached": _removed, ...es } = TRANSLATIONS.es;
    expect(resolveMessage("statusBar.detached", "es", {}, { es })).toBe("DETACHED");
    expect(resolveMessage("statusBar.releaseToStop", "es", {}, { es })).toBe(
      "Suelta para detener",
    );
  });

  it("rejects wrong keys and variables when type-checked", () => {
    // Never called: `npm run typecheck` is the check.
    const wrongCalls = () => {
      // @ts-expect-error unknown key
      message("statusBar.unknown");
      // @ts-expect-error missing variable
      message("statusBar.holdToRecord");
      // @ts-expect-error misnamed variable
      message("statusBar.holdToRecord", { key: "Ctrl+R" });
      // @ts-expect-error missing count
      message("statusBar.holdDeliveryCount", {});
    };
    expect(wrongCalls).toBeTypeOf("function");
  });
});
