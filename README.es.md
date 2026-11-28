<p align="center">
  <img src="src-tauri/icons/icon.png" width="160" alt="Agents Commander logo" />
</p>

<h1 align="center">Agents Commander</h1>

<p align="center">
  <a href="README.md">English</a> ·
  <a href="README.es.md">Español</a> ·
  <a href="README.pt-BR.md">Português (Brasil)</a> ·
  <a href="README.zh-CN.md">简体中文</a>
</p>

> La versión canónica es el [`README.md`](README.md) en inglés y puede estar más actualizada que esta traducción.

<p align="center">
  <b>Que tu experiencia no se pierda entre sesiones. Conviértela en tu propio ecosistema de agentes.</b> Para quienes desarrollan en solitario o en Teams: guarda roles, skills y experiencia registrada en tu repositorio, mejóralos a partir del trabajo real y lleva esa configuración a tu próxima tarea. Tus agentes de programación se ejecutan en terminales reales; tú decides cómo trabajan juntos.
</p>

<p align="center">
  <a href="https://github.com/mblua/AgentsCommander/releases/latest"><img src="https://img.shields.io/github/v/release/mblua/AgentsCommander?style=flat-square&color=00d4ff&label=release" alt="GitHub release" /></a>
  <a href="https://github.com/mblua/AgentsCommander/actions/workflows/release.yml"><img src="https://img.shields.io/github/actions/workflow/status/mblua/AgentsCommander/release.yml?style=flat-square&label=build" alt="Build" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue?style=flat-square" alt="License: MIT" /></a>
  <a href="https://github.com/mblua/AgentsCommander/stargazers"><img src="https://img.shields.io/github/stars/mblua/AgentsCommander?style=flat-square&color=00d4ff&label=stars" alt="GitHub stars" /></a>
  <a href="https://tauri.app"><img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri%202-dea584?style=flat-square&logo=rust" alt="Built with Rust + Tauri 2" /></a>
</p>


<p align="center">
  <a href="https://agentscommander.org/"><b>Explora el ecosistema</b></a>
  &nbsp;·&nbsp;
  <a href="#get-started"><b>Primeros pasos</b></a>
  &nbsp;·&nbsp;
  <a href="docs/quickstart.md"><b>Tu primer Team</b></a>
</p>

https://github.com/user-attachments/assets/51a00436-e6e1-4e79-acb8-fe3a143a3df4

<a id="get-started"></a>

## Primeros pasos

<a id="install-with-a-coding-agent"></a>

Usa tus propias CLI de agentes de programación, tus cuentas y tu acceso a modelos. Elige cómo quieres instalar AgentsCommander.

### 1. Instalar con npm

Requiere Node.js 18 o posterior y npm. Ejecuta:

```bash
npm install -g --allow-scripts=@mblua/agentscommander @mblua/agentscommander@latest
```

Luego, inicia la aplicación:

```bash
agentscommander
```

Consulta la [guía de npm](npm/README.md) para conocer las plataformas compatibles, cómo verificar la instalación y cómo conservar tu configuración al actualizar.

### 2. Instalar con winget en Windows

```powershell
winget install --id mblua.AgentsCommander --exact --source winget
```

### 3. Pedírselo a tu agente de programación

Pega esto en el agente de programación que ya usas:

```text
Install the stable version of AgentsCommander with npm install -g --allow-scripts=@mblua/agentscommander @mblua/agentscommander@latest.
Verify that it works, tell me how to launch it, and explain the basic concepts used by AgentsCommander: Agents-Matrix, Teams, and Rooms.
```

¿Prefieres descargar una versión publicada? Consulta [GitHub Releases](https://github.com/mblua/AgentsCommander/releases/latest) y la [guía de instalación](docs/install-with-agent.md) para encontrar el archivo correcto y los pasos de verificación. En macOS, la instalación se hace con npm.

**Compatibilidad con plataformas:** Windows es la principal plataforma compatible. Linux tiene una cobertura de pruebas media; macOS usa npm y tiene una cobertura de pruebas muy baja. Consulta los [detalles de cada plataforma](#platform-support) antes de instalar. Antes de actualizar una instalación existente, sigue las [instrucciones para respaldar la configuración](npm/README.md#resolve-versions-and-preserve-configuration).

## Tu experiencia debe acompañarte en la próxima tarea

Una sesión útil deja más que código: un rol más claro, una skill probada, un error registrado o una mejor forma de delegar. Guarda esas lecciones en archivos que puedas revisar y mejorar, y lleva esa configuración a tu próxima tarea.

**AgentsCommander es un espacio de experimentación y un meta-harness de código abierto para agentes de programación.** Tus agentes conservan sus propias herramientas y se ejecutan en terminales reales. AgentsCommander aporta el espacio de trabajo que los rodea: roles, skills, Teams reutilizables, Rooms y una coordinación que puedes inspeccionar.

Empieza con un agente configurado a tu manera o crea un Team con un orquestador y los especialistas que elijas. Tú aportas tus CLI, tus cuentas y tu acceso a modelos.

## Crear → Usar → Mejorar → Reutilizar

1. **Crea tu configuración.** Define los agentes, sus roles y sus skills. Usa un agente en el día a día o agrupa varios en un Team.
2. **Úsala en trabajo real.** Activa un Team como Room, asigna una tarea a su orquestador y sigue las terminales y los mensajes. Abre otra Room para otra tarea.
3. **Mejórala a partir de la evidencia.** Revisa mensajes, errores registrados, planes, notas, pruebas y diffs. Puedes hacerlo por tu cuenta o preparar un equipo de agentes para esa revisión.
4. **Reutiliza lo que funciona.** Mejora los roles, las skills y las instrucciones que mantienes, versiona la configuración reutilizable y llévala a la próxima tarea.

Tú decides qué registrar y mejorar. Este flujo de trabajo conserva el conocimiento explícito en archivos; no entrena modelos automáticamente ni garantiza mejores resultados.

## Empieza con un agente. Haz crecer tu propio ecosistema.

- **En solitario:** asigna a un agente un rol y las skills que necesita. Sigue mejorando su configuración a medida que aprendes qué funciona.
- **Teams:** define una sola vez un orquestador y agentes especialistas. Activa el Team como una Room para cada tarea, con sus propias réplicas de agentes y clones de repositorios.
- **Varias Rooms:** ejecuta tareas independientes en espacios de trabajo separados y dirige a sus orquestadores desde el Root Agent.

Los roles, las skills, los mensajes, los errores registrados, los planes y las notas son archivos de texto plano que puedes inspeccionar con herramientas de desarrollo comunes. Comparte la configuración revisada mediante Git; mantén por separado las credenciales y el estado de ejecución local de cada máquina. No todos los archivos de ejecución deben estar bajo control de versiones.

## El harness que rodea a tus agentes de programación

- **Terminales reales, CLI reales.** Claude Code, Codex, Antigravity y Pi tienen integraciones dedicadas. Otras CLI basadas en shell, incluida OpenCode, pueden usarse mediante agentes personalizados; no todas las funciones de integración están disponibles para los comandos personalizados.
- **Delegación que puedes inspeccionar.** Los orquestadores envían briefs y reúnen las respuestas como mensajes Markdown con marca de tiempo en el disco.
- **Espacios de trabajo separados para tareas separadas.** Las Rooms tienen sus propios clones de repositorios y su propio estado de trabajo. Las restricciones de escritura de los agentes son instrucciones, no un sandbox de seguridad cuyo cumplimiento esté garantizado.
- **Retoma el trabajo desde un estado explícito.** Las Rooms conservan archivos y mensajes. Las CLI compatibles también pueden usar un traspaso por escrito y una limpieza del contexto sin garantía de éxito (best-effort); es posible que los wrappers no compatibles no admitan ese flujo.
- **Experimenta con tu configuración.** Vuelve a ejecutar un brief con distintos roles, skills o perfiles de CLI, y luego inspecciona por tu cuenta las pruebas, los diffs, los mensajes y la salida de la terminal.
- **Mantén el trabajo a la vista.** Sigue las terminales de los agentes y el estado de las sesiones desde una sola ventana de escritorio. Si quieres, conecta Telegram para recibir novedades, respuestas e imágenes.
- **Estado del proyecto local, sin telemetría.** Consulta el [contrato de almacenamiento y copias de seguridad](https://github.com/mblua/AgentsCommander/issues/1118) antes de mover o eliminar el estado de la aplicación, y [Privacidad](PRIVACY.md) para conocer los servicios externos opcionales.

<a id="60-second-quickstart"></a>

## Inicio rápido: tu primer Team

1. **Instala e inicia** AgentsCommander con [npm o tu agente de programación](#get-started) y abre la aplicación.
2. **Abre un proyecto**: haz clic en `New Project` en la barra lateral y selecciona una carpeta vacía. AC crea allí un Project AC Root (`.ac/`).
3. **Crea un Team**: agrega un orquestador y un agente de trabajo, cada uno con un prompt de rol. [Teams y Rooms](docs/agents/teams-and-workgroups.md) explica el proceso paso a paso.
4. **Inicia el orquestador**: elige Claude Code, Codex, Antigravity, Pi u OpenCode en el menú desplegable. Pídele que envíe un mensaje de saludo al agente de trabajo. La terminal de ese agente recibe una notificación de archivo y responde en tiempo real.

Guía completa: [`docs/quickstart.md`](docs/quickstart.md).

## ¿Qué vas a crear?

Usa tu ecosistema para desarrollar funcionalidades, hacer revisiones independientes, coordinar refactorizaciones, investigar o ejecutar tareas prolongadas con seguimiento desde el teléfono. Crea distintos equipos para distintos trabajos y mejóralos a partir de la evidencia que deja su trabajo.

Consulta las [recetas de flujos de trabajo](docs/use-cases.md) o comparte tu propia configuración con la comunidad.

## Principios de diseño

Nada de esto es casual.

- **Empezar con archivos y CLI.** AgentsCommander mantiene el flujo de trabajo principal en archivos de texto plano y sesiones de terminal reales.
- **La configuración es código fuente.** La configuración canónica de agentes, Teams y Loops está en archivos Markdown, JSON y TOML de texto plano dentro del árbol `.ac/` de cada proyecto. Haz commit de esos archivos compartidos y revísalos como si fueran código. El estado de ejecución y el estado local de cada máquina que Git ignora (Rooms, estado de los Loops y ajustes locales del proyecto) también pueden estar en `.ac/`; mantenlos diferenciados de la configuración versionada.
- **Archivos antes que bases de datos.** La configuración compartida y los mensajes entre agentes usan archivos de texto plano fáciles de inspeccionar y depurar. Se pueden incorporar bases de datos en las rutas de ejecución donde el rendimiento es crítico, sin ocultar cómo se define un Team ni cómo se coordinan sus agentes.
- **Un agente = un directorio.** Un agente se define mediante un archivo `CLAUDE.md` (o un archivo equivalente de prompt de rol) dentro de su propio directorio. Está prohibido tener varios prompts de rol en el mismo directorio o en sus subdirectorios. Los agentes de programación asumen que todo el contenido de su directorio de trabajo es contexto relevante; si coexistieran dos prompts de rol, un agente podría leer el rol de otro y filtrar contexto.

## Documentación

- [Guía de instalación](docs/install-with-agent.md): descarga de versiones publicadas, compatibilidad con plataformas, verificación y reversión
- [Guía de npm](npm/README.md): instalación del paquete, inicio y actualizaciones
- [Inicio rápido](docs/quickstart.md): de la aplicación instalada al primer agente en ejecución
- [Conceptos](docs/concepts.md): agente, Team, Room, orquestador, brief
- [Teams y Rooms](docs/agents/teams-and-workgroups.md): orquestadores, miembros, briefs, mensajería
- [Funciones](docs/features/): [perfiles de agentes de programación](docs/features/coding-agent-profiles.md), [cierre automático de sesiones](docs/features/session-auto-close.md), [semilla de configuración (config seed)](docs/features/config-seed.md), [manifiesto de semillas (seed manifest)](docs/features/seed-manifest.md), [agentes de programación en contenedores](docs/features/container-coding-agents.md), puente de Telegram con envío de imágenes y capturas de pantalla, voz a texto, instancias portátiles
- [Referencia](docs/reference/): CLI completa, esquema de `settings.json`, arquitectura, filtrado de logs
- [Hoja de ruta](ROADMAP.md) · [Registro de cambios](CHANGELOG.md) · [Guía de estilo de la documentación](docs/style-guide.md)

<a id="platform-support"></a>

## Compatibilidad con plataformas

| Plataforma | Arquitectura nativa | Estado |
|---|---|---|
| **Windows 10 1809+ / Windows 11** | x86_64 / AMD64 | Totalmente compatible; plataforma principal de desarrollo y validación de versiones. |
| **Linux** | x86_64 / AMD64 | Compatible, con una cobertura de pruebas media; algunas funciones no se han probado o no son compatibles, así que es posible que encuentres algunos problemas. Confirma la limitación antes de instalar. |
| **macOS** | Cualquiera | Compatible solo mediante npm, con una cobertura de pruebas muy baja; es de esperar que haya errores. |
| **Otras combinaciones** | Cualquiera | No compatibles; no sustituyas los archivos por otros ni uses emulación como alternativa de instalación. |

Que una versión incluya un artefacto no significa que se prometa compatibilidad. La [guía de instalación canónica](docs/install-with-agent.md) define los requisitos operativos y enumera las funciones verificadas exclusivas de Windows.

## Confianza

AgentsCommander no recopila telemetría, datos analíticos ni datos de uso. Las funciones opcionales (Telegram Bridge, Voice-to-Text y la clasificación de Jev para [Rooms cogestionadas](docs/features/co-managed-rooms.md), que envía el texto capturado de los agentes solo cuando el interruptor global `coManagedEnabled`, desactivado de forma predeterminada mientras está en desarrollo, está activado, la opción de una Room está activada y hay una clave de Jev configurada) transmiten datos a servicios externos solo cuando las activas; consulta [`PRIVACY.md`](PRIVACY.md).

## Comunidad

- **Conversa sobre configuraciones y comparte lo que aprendes**: únete al [Discord oficial](https://discord.gg/EcwW5KvDCy).
- **Mira videos**: [Mariano Blua en YouTube](https://www.youtube.com/@marianoblua).
- **Preguntas, ideas y demostraciones**: [GitHub Discussions](https://github.com/mblua/AgentsCommander/discussions).
- **Informes de errores y solicitudes de funciones**: [GitHub Issues](https://github.com/mblua/AgentsCommander/issues).
- **Próximos pasos**: [`ROADMAP.md`](ROADMAP.md).

### Ayuda a ampliar la compatibilidad con Linux y macOS

Linux es compatible, con una cobertura de pruebas media, y macOS lo es mediante npm, con una cobertura de pruebas muy baja. Ambos niveles de compatibilidad necesitan informes que permitan convertir las carencias en correcciones. Si algo falla en cualquiera de estas plataformas, abre un [issue de GitHub](https://github.com/mblua/AgentsCommander/issues) reproducible con la versión de tu sistema operativo, la arquitectura nativa, la versión de AgentsCommander o el archivo exacto de la versión publicada, los pasos exactos, el resultado esperado, el resultado real y los logs relevantes sin datos sensibles. Si quieres contribuir, sigue [`CONTRIBUTING.md`](CONTRIBUTING.md); la [guía de instalación](docs/install-with-agent.md#help-extend-linux-and-macos-support) incluye una plantilla de informe que puedes copiar.

## Contribuir

Consulta [`CONTRIBUTING.md`](CONTRIBUTING.md): nombres de ramas, compilación local, configuración del filtro de logs y guía de estilo de la documentación.

## Agradecimientos

AgentsCommander se apoya en el trabajo de:

- **[@msitarzewski/agency-agents](https://github.com/msitarzewski/agency-agents)**: biblioteca comunitaria de plantillas de roles de agentes. AC puede descargar una caché explícita para uso sin conexión con `agency-templates update`; el inicio normal y la exploración de roles nunca acceden a la red. Muchas gracias a quienes mantienen el proyecto por conservarlo abierto.

También: Tauri, SolidJS, xterm.js, portable-pty, axum y tokio; la capa de herramientas sin la cual esta aplicación sería imposible.

## Autor

A Mariano le apasionan el desarrollo de software, la IA y blockchain. Se acerca al mundo con una profunda curiosidad, siempre maravillado por la vida y el universo. Por encima de todo, es padre, y esa sigue siendo la parte más maravillosa de su vida.

**Mariano Blua**: [GitHub](https://github.com/mblua) · [LinkedIn](https://www.linkedin.com/in/mariano-blua/) · [X](https://x.com/MarianoBlua)

## Licencia

[MIT](LICENSE)
