import type { Message } from "../catalog";

type Translation = Readonly<{ source: Message; text: Message }>;

// Each `source` is a hand-written copy of the English text this Spanish was reviewed against.
// Do not import the English catalog: the outdated check would then always pass.
export const welcome = {
  "welcome.title": { source: "Welcome", text: "Te damos la bienvenida" },
  "welcome.intro": {
    source: "Welcome to AgentsCommander! Let's set up your first Coding Agent.",
    text:
      "¡Te damos la bienvenida a AgentsCommander! " +
      "Configuremos tu primer agente de programación.",
  },
  "welcome.dialogLabel": {
    source: "Set up your first Coding Agent",
    text: "Configura tu primer agente de programación",
  },
  "welcome.loadingCatalog": { source: "Loading catalog…", text: "Cargando catálogo…" },
  "welcome.sourceChanged": {
    source: "Catalog source changed",
    text: "Cambió el origen del catálogo",
  },
  "welcome.catalogUnavailable": {
    source: "Catalog unavailable",
    text: "Catálogo no disponible",
  },
  "welcome.reloadCatalog": { source: "Reload catalog", text: "Recargar catálogo" },
  "welcome.catalogEmpty": {
    source: "No catalog agents available",
    text: "No hay agentes disponibles en el catálogo",
  },
  "welcome.customAgent": { source: "Custom Agent", text: "Agente personalizado" },
  "welcome.customDescription": {
    source: "Configure your own Coding Agent",
    text: "Configura tu propio agente de programación",
  },
  "welcome.vendor": { source: "by {vendor}", text: "de {vendor}" },
  "welcome.installed": { source: "Installed", text: "Instalado" },
  "welcome.notInstalled": { source: "Not installed", text: "No instalado" },
  "welcome.notNeeded": { source: "Not needed", text: "No hace falta" },
  "welcome.supportLow": {
    source: "AC Support: Experimental",
    text: "Soporte de AC: Experimental",
  },
  "welcome.supportMedium": { source: "AC Support: Beta", text: "Soporte de AC: Beta" },
  "welcome.supportHigh": { source: "AC Support: Stable", text: "Soporte de AC: Estable" },
  "welcome.supportHelpLow": {
    source:
      "Support for this Coding Agent in AgentsCommander is still experimental. " +
      "If something does not work well here (blocking menus, etc.), " +
      "please report it to the AgentsCommander project. Thank you!",
    text:
      "La compatibilidad de AgentsCommander con este agente de programación aún es experimental. " +
      "Si algo no funciona bien aquí (menús que bloquean, etc.), " +
      "infórmalo al proyecto AgentsCommander. ¡Gracias!",
  },
  "welcome.supportHelpMedium": {
    source:
      "Support for this Coding Agent in AgentsCommander is in beta. Most things should work; " +
      "please report any issue you find to the AgentsCommander project. Thank you!",
    text:
      "La compatibilidad de AgentsCommander con este agente de programación está en beta. " +
      "Casi todo debería funcionar; " +
      "informa cualquier problema que encuentres al proyecto AgentsCommander. ¡Gracias!",
  },
  "welcome.supportHelpHigh": {
    source:
      "This Coding Agent is well supported in AgentsCommander. If you still run into an issue, " +
      "please report it to the AgentsCommander project. Thank you!",
    text:
      "AgentsCommander ofrece buena compatibilidad con este agente de programación. " +
      "Si aun así tienes un problema, infórmalo al proyecto AgentsCommander. ¡Gracias!",
  },
  "welcome.selectAgent": {
    source: "Select {agent}, {status}",
    text: "Seleccionar {agent}, {status}",
  },
  "welcome.selectAgentSupport": {
    source: "Select {agent}, {status}, {support}",
    text: "Seleccionar {agent}, {status}, {support}",
  },
  "welcome.copy": { source: "Copy", text: "Copiar" },
  "welcome.copyCommand": {
    source: "Copy the install command for {agent}",
    text: "Copiar el comando de instalación de {agent}",
  },
  "welcome.commandCopied": { source: "Command copied", text: "Comando copiado" },
  "welcome.install": { source: "Install", text: "Instalar" },
  "welcome.installing": { source: "Installing...", text: "Instalando..." },
  "welcome.installAgent": { source: "Install {agent}", text: "Instalar {agent}" },
  "welcome.installUnavailable": {
    source: "Install is unavailable; see the app log.",
    text: "No se puede instalar; consulta el registro de la app.",
  },
  "welcome.installFailed": { source: "Install failed.", text: "Falló la instalación." },
  "welcome.installFailedLog": {
    source: "Install failed; see the app log.",
    text: "Falló la instalación; consulta el registro de la app.",
  },
  "welcome.showOutput": { source: "Show output", text: "Mostrar salida" },
  "welcome.hideOutput": { source: "Hide output", text: "Ocultar salida" },
  "welcome.showAgentOutput": {
    source: "Show the install output for {agent}",
    text: "Mostrar la salida de la instalación de {agent}",
  },
  "welcome.hideAgentOutput": {
    source: "Hide the install output for {agent}",
    text: "Ocultar la salida de la instalación de {agent}",
  },
  "welcome.agentOutput": {
    source: "Install output for {agent}",
    text: "Salida de la instalación de {agent}",
  },
  "welcome.agentName": { source: "Agent name", text: "Nombre del agente" },
  "welcome.agentPlaceholder": { source: "My Agent", text: "Mi agente" },
  "welcome.command": { source: "Command", text: "Comando" },
  "welcome.cancel": { source: "Cancel", text: "Cancelar" },
  "welcome.setUp": {
    source: "Set up Coding Agent",
    text: "Configurar agente de programación",
  },
  "welcome.settingUp": { source: "Setting up...", text: "Configurando..." },
  "welcome.configured": { source: " configured!", text: ": ¡configuración lista!" },
  "welcome.moreLater": {
    source: "You can add more Coding Agents later in Settings.",
    text: "Puedes agregar más agentes de programación después en Settings.",
  },
  "welcome.getStarted": { source: "Get started", text: "Comenzar" },
  "welcome.languageHelp": {
    source:
      "Applies immediately to this app or browser only, even if you cancel. " +
      "During Preview, only the terminal status bar and this dialog are translated. " +
      "You can change this later in Settings.",
    text:
      "Se aplica de inmediato solo en esta app o navegador, aunque canceles. " +
      "Durante la vista previa, solo se traducen la barra de estado de la terminal " +
      "y este cuadro de diálogo. Puedes cambiarlo después en Settings.",
  },
  "welcome.languageError": {
    source: "Could not save the language. The previous language is still active.",
    text: "No se pudo guardar el idioma. El idioma anterior sigue activo.",
  },
} satisfies Record<string, Translation>;
