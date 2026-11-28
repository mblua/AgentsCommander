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

> 英文版 [`README.md`](README.md) 为权威版本，内容可能比本译文更新。

<p align="center">
  <b>别再让经验随会话结束而消失，把它沉淀到你自己的智能体生态中。</b>无论你是独立开发，还是使用 Team：都可以把角色、skill 和记录下来的经验保存在代码仓库中，在实际工作中不断打磨，并将这套配置带到下一个任务。你的编程智能体在真实终端中运行，如何协作由你决定。
</p>

<p align="center">
  <a href="https://github.com/mblua/AgentsCommander/releases/latest"><img src="https://img.shields.io/github/v/release/mblua/AgentsCommander?style=flat-square&color=00d4ff&label=release" alt="GitHub release" /></a>
  <a href="https://github.com/mblua/AgentsCommander/actions/workflows/release.yml"><img src="https://img.shields.io/github/actions/workflow/status/mblua/AgentsCommander/release.yml?style=flat-square&label=build" alt="Build" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue?style=flat-square" alt="License: MIT" /></a>
  <a href="https://github.com/mblua/AgentsCommander/stargazers"><img src="https://img.shields.io/github/stars/mblua/AgentsCommander?style=flat-square&color=00d4ff&label=stars" alt="GitHub stars" /></a>
  <a href="https://tauri.app"><img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri%202-dea584?style=flat-square&logo=rust" alt="Built with Rust + Tauri 2" /></a>
</p>


<p align="center">
  <a href="https://agentscommander.org/"><b>探索生态</b></a>
  &nbsp;·&nbsp;
  <a href="#get-started"><b>开始使用</b></a>
  &nbsp;·&nbsp;
  <a href="docs/quickstart.md"><b>你的第一个 Team</b></a>
</p>

https://github.com/user-attachments/assets/51a00436-e6e1-4e79-acb8-fe3a143a3df4

<a id="get-started"></a>

## 开始使用

<a id="install-with-a-coding-agent"></a>

你需要自备编程智能体 CLI、账号和模型访问权限。请选择 AgentsCommander 的安装方式。

### 1. 使用 npm 安装

需要 Node.js 18 或更高版本以及 npm。运行：

```bash
npm install -g --allow-scripts=@mblua/agentscommander @mblua/agentscommander@latest
```

然后启动：

```bash
agentscommander
```

有关支持的平台、安装验证以及升级时如何保留配置，请参阅 [npm 指南](npm/README.md)。

### 2. 在 Windows 上使用 winget 安装

```powershell
winget install --id mblua.AgentsCommander --exact --source winget
```

### 3. 让编程智能体帮你安装

将以下内容粘贴到你正在使用的编程智能体中：

```text
Install the stable version of AgentsCommander with npm install -g --allow-scripts=@mblua/agentscommander @mblua/agentscommander@latest.
Verify that it works, tell me how to launch it, and explain the basic concepts used by AgentsCommander: Agents-Matrix, Teams, and Rooms.
```

想直接下载发行版？请前往 [GitHub Releases](https://github.com/mblua/AgentsCommander/releases/latest)，并参阅[安装指南](docs/install-with-agent.md)，了解应下载哪个文件以及如何验证。macOS 通过 npm 安装。

**平台支持**：Windows 是主要支持的平台。Linux 的测试覆盖程度中等；macOS 通过 npm 安装，测试覆盖程度非常低。安装前请查看[平台详情](#platform-support)。更新现有安装前，请按照[配置备份说明](npm/README.md#resolve-versions-and-preserve-configuration)操作。

## 让经验延续到下一个任务

一次有价值的会话，留下的不只是代码，还可能是更清晰的角色、经过测试的 skill、一条错误记录，或更好的任务委派方式。把这些经验保存在可以审查和改进的文件中，再将这套配置带到下一个任务。

**AgentsCommander 是面向编程智能体的开源实验场和 meta-harness**。你的智能体继续使用各自的工具，并在真实终端中运行。AgentsCommander 在此之上提供配套的工作空间，涵盖角色、skill、可复用的 Team、Room，以及可供你检查的协作过程。

你可以从一个按自己的方式配置的智能体开始，也可以组建一个 Team，由一个编排者和你挑选的专业智能体组成。CLI、账号和模型访问权限由你自备。

## 创建 → 使用 → 打磨 → 复用

1. **创建配置**。定义智能体及其角色和 skill。日常可以使用单个智能体，也可以将多个智能体组成一个 Team。
2. **用于实际工作**。将 Team 激活为 Room，给编排者分配任务，并跟踪终端和消息。如需处理另一个任务，再打开一个 Room。
3. **根据证据打磨**。审查消息、错误记录、计划、笔记、测试和 diff。你可以自己完成，也可以准备一组智能体来做这项审查。
4. **复用有效的做法**。改进你维护的角色、skill 和指令，对可复用的配置进行版本管理，并将其用于下一个任务。

记录什么、改进什么，都由你决定。这套工作流将显性知识保存在文件中；它不会自动训练模型，也不保证效果更好。

## 从一个智能体开始，发展你自己的生态

- **独立使用**：为智能体设定角色，并提供所需的 skill。随着你逐步了解哪些做法有效，持续打磨它的配置。
- **Team**：编排者和专业智能体只需定义一次。针对每个任务将 Team 激活为 Room，每个 Room 都有自己的智能体副本和代码仓库克隆。
- **多个 Room**：在相互独立的工作空间中运行互不依赖的任务，并通过 Root Agent 指挥各个 Room 的编排者。

角色、skill、消息、错误记录、计划和笔记都是普通文件，可以用常规开发工具查看。通过 Git 共享经过审查的配置；凭据和仅限本机的运行时状态应分开保存。并非所有运行时文件都适合纳入版本控制。

## 编程智能体的外围 harness

- **真实终端，真实 CLI**。Claude Code、Codex、Antigravity 和 Pi 有专门的集成。包括 OpenCode 在内的其他基于 shell 的 CLI 可以通过自定义智能体使用；自定义命令并不支持所有集成功能。
- **可检查的任务委派**。编排者发送 brief 并收集回复，这些内容都以带时间戳的 Markdown 消息形式保存在磁盘上。
- **不同任务使用不同的工作空间**。每个 Room 都有自己的代码仓库克隆和工作状态。对智能体的写入限制只是指令，而不是强制执行的安全沙箱。
- **从显式状态恢复工作**。Room 会保留文件和消息。兼容的 CLI 还可以使用书面交接，并尽力清除上下文（best-effort）；不受支持的 wrapper 可能无法使用这一流程。
- **对配置进行实验**。使用不同的角色、skill 或 CLI 配置方案重新运行同一份 brief，然后自行检查测试、diff、消息和终端输出。
- **随时了解工作情况**。在一个桌面窗口中跟踪智能体终端和会话状态。你还可以选择连接 Telegram，支持的内容包括最新动态、回复和图片。
- **项目状态保存在本地，无遥测**。移动或删除应用状态前，请参阅[存储与备份约定](https://github.com/mblua/AgentsCommander/issues/1118)；有关可选的外部服务，请参阅[隐私说明](PRIVACY.md)。

<a id="60-second-quickstart"></a>

## 快速入门：你的第一个 Team

1. **安装并启动**：[使用 npm 或通过编程智能体](#get-started)安装，然后打开 AgentsCommander。
2. **打开项目**：点击侧边栏中的 `New Project`，选择一个空文件夹。AC 会在其中创建 Project AC Root（`.ac/`）。
3. **创建 Team**：添加一个编排者和一个工作智能体，并分别设置角色提示词。具体步骤请参阅 [Team 与 Room](docs/agents/teams-and-workgroups.md)。
4. **启动编排者**：从下拉菜单中选择 Claude Code、Codex、Antigravity、Pi 或 OpenCode。让编排者向工作智能体发送一条问候消息。工作智能体的终端会收到文件通知，并实时回复。

完整教程：[`docs/quickstart.md`](docs/quickstart.md)。

## 你打算构建什么？

你可以将自己的生态用于功能开发、独立审查、协同重构、研究，或可通过手机查看进展的长时间任务。为不同的工作组建不同的团队，并根据它们在工作中留下的依据不断打磨。

请参阅[工作流示例](docs/use-cases.md)，或与社区分享你自己的配置。

## 设计原则

这些都是有意为之。

- **从文件和 CLI 出发**。AgentsCommander 的核心工作流始终基于普通文件和真实的终端会话。
- **配置即源代码**。智能体、Team 和 Loop 的权威配置以普通的 Markdown、JSON 和 TOML 文件形式存放在每个项目的 `.ac/` 目录树中。请提交这些共享文件，并像审查代码一样审查它们。被 Git 忽略的运行时状态和本机状态（Room、Loop 状态以及项目本地设置）也可以存放在 `.ac/` 中；请将它们与纳入版本管理的配置区分开来。
- **文件优先于数据库**。共享配置和智能体间的消息使用易于查看和调试的普通文件。对于性能关键的运行时路径，可以引入数据库，但不能因此掩盖 Team 的定义方式或其智能体的协作方式。
- **一个智能体 = 一个目录**。每个智能体都由其自身目录中的 `CLAUDE.md` 文件（或等效的角色提示词文件）定义。禁止在同一目录或其子目录中放置多个角色提示词。编程智能体会假定工作目录中的所有内容都是相关上下文；如果两个角色提示词并存，一个智能体就可能读取另一个智能体的角色，造成上下文泄漏。

## 文档

- [安装指南](docs/install-with-agent.md)：发行版下载、平台支持、验证和回滚
- [npm 指南](npm/README.md)：软件包安装、启动和升级
- [快速入门](docs/quickstart.md)：从安装好应用到运行第一个智能体
- [概念](docs/concepts.md)：智能体、Team、Room、编排者、brief
- [Team 与 Room](docs/agents/teams-and-workgroups.md)：编排者、成员、brief、消息传递
- [功能](docs/features/)：[编程智能体配置方案](docs/features/coding-agent-profiles.md)、[会话自动关闭](docs/features/session-auto-close.md)、[配置种子（config seed）](docs/features/config-seed.md)、[种子清单（seed manifest）](docs/features/seed-manifest.md)、[容器中的编程智能体](docs/features/container-coding-agents.md)、支持发送图片和屏幕截图的 Telegram 桥接、语音转文字、便携式实例
- [参考](docs/reference/)：完整 CLI、`settings.json` schema、架构、日志过滤
- [路线图](ROADMAP.md) · [更新日志](CHANGELOG.md) · [文档风格指南](docs/style-guide.md)

<a id="platform-support"></a>

## 平台支持

| 平台 | 原生架构 | 状态 |
|---|---|---|
| **Windows 10 1809+ / Windows 11** | x86_64 / AMD64 | 完全支持；主要的开发和发行验证平台。 |
| **Linux** | x86_64 / AMD64 | 支持，测试覆盖程度中等；部分功能未经测试或不受支持，预计使用中会遇到一些问题。安装前请确认相关限制。 |
| **macOS** | 任意 | 仅支持通过 npm 安装，测试覆盖程度非常低；预计会出现错误。 |
| **其他组合** | 任意 | 不支持；请勿使用其他发行文件代替，也不要将模拟运行作为备用安装方案。 |

发行版中包含某个构建产物，并不代表承诺支持相应平台。[权威安装指南](docs/install-with-agent.md)规定了操作上的准入条件，并列出了经过验证的 Windows 专属功能。

## 信任

AgentsCommander 不收集遥测数据、分析数据或使用数据。可选功能（Telegram Bridge、Voice-to-Text，以及用于[共同管理的 Room](docs/features/co-managed-rooms.md) 的 Jev 分类）仅在你启用后才会向外部服务传输数据。其中，Jev 分类仅在以下条件全部满足时才会发送捕获的智能体文本：全局开关 `coManagedEnabled` 已开启（该功能仍在开发中，此开关目前默认关闭）、某个 Room 的标志已开启，并且已设置 Jev 密钥。详情请参阅 [`PRIVACY.md`](PRIVACY.md)。

## 社区

- **讨论配置，分享经验**：加入[官方 Discord](https://discord.gg/EcwW5KvDCy)。
- **观看视频**：[Mariano Blua 的 YouTube 频道](https://www.youtube.com/@marianoblua)。
- **提问、交流想法、展示成果**：[GitHub Discussions](https://github.com/mblua/AgentsCommander/discussions)。
- **报告 bug、提出功能请求**：[GitHub Issues](https://github.com/mblua/AgentsCommander/issues)。
- **后续计划**：[`ROADMAP.md`](ROADMAP.md)。

### 帮助扩展对 Linux 和 macOS 的支持

Linux 受支持，测试覆盖程度中等；macOS 通过 npm 获得支持，测试覆盖程度非常低。这两个支持级别都需要用户反馈，才能将不足之处转化为修复。如果在其中任一平台上遇到异常，请提交可复现的 [GitHub issue](https://github.com/mblua/AgentsCommander/issues)，并注明操作系统版本、原生架构、AgentsCommander 版本或确切的发行文件、具体步骤、预期结果、实际结果，以及已去除敏感信息的相关日志。贡献者可参阅 [`CONTRIBUTING.md`](CONTRIBUTING.md)；[安装指南](docs/install-with-agent.md#help-extend-linux-and-macos-support)中提供了可直接复制的报告模板。

## 参与贡献

请参阅 [`CONTRIBUTING.md`](CONTRIBUTING.md)，了解分支命名、本地构建、日志过滤器设置和文档风格指南。

## 致谢

AgentsCommander 的实现离不开以下项目：

- **[@msitarzewski/agency-agents](https://github.com/msitarzewski/agency-agents)**：由社区维护的智能体角色模板库。AC 可以通过显式运行 `agency-templates update` 下载供离线使用的缓存；正常启动和浏览角色时绝不会访问网络。衷心感谢维护者让该项目保持开放。

此外，还要感谢 Tauri、SolidJS、xterm.js、portable-pty、axum 和 tokio；没有这些工具链层面的支持，就不可能有这款应用。

## 作者

Mariano 热爱软件开发、AI 和区块链，对世界怀有深切的好奇心，也始终为生命和宇宙而惊叹。最重要的是，Mariano 是一位父亲，而这始终是其生命中最美好的部分。

**Mariano Blua**：[GitHub](https://github.com/mblua) · [LinkedIn](https://www.linkedin.com/in/mariano-blua/) · [X](https://x.com/MarianoBlua)

## 许可证

[MIT](LICENSE)
