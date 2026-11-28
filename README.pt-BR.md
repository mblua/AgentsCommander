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

> A versão canônica é o [`README.md`](README.md) em inglês, que pode estar mais atualizado do que esta tradução.

<p align="center">
  <b>Não deixe sua experiência se perder entre sessões. Transforme-a no seu próprio ecossistema de agentes.</b> Para quem desenvolve individualmente ou em Teams: mantenha papéis, skills e experiência registrada no seu repositório, aprimore-os com base em trabalho real e leve essa configuração para a próxima tarefa. Seus agentes de programação são executados em terminais reais; você decide como eles trabalham juntos.
</p>

<p align="center">
  <a href="https://github.com/mblua/AgentsCommander/releases/latest"><img src="https://img.shields.io/github/v/release/mblua/AgentsCommander?style=flat-square&color=00d4ff&label=release" alt="GitHub release" /></a>
  <a href="https://github.com/mblua/AgentsCommander/actions/workflows/release.yml"><img src="https://img.shields.io/github/actions/workflow/status/mblua/AgentsCommander/release.yml?style=flat-square&label=build" alt="Build" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue?style=flat-square" alt="License: MIT" /></a>
  <a href="https://github.com/mblua/AgentsCommander/stargazers"><img src="https://img.shields.io/github/stars/mblua/AgentsCommander?style=flat-square&color=00d4ff&label=stars" alt="GitHub stars" /></a>
  <a href="https://tauri.app"><img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri%202-dea584?style=flat-square&logo=rust" alt="Built with Rust + Tauri 2" /></a>
</p>


<p align="center">
  <a href="https://agentscommander.org/"><b>Explore o ecossistema</b></a>
  &nbsp;·&nbsp;
  <a href="#get-started"><b>Primeiros passos</b></a>
  &nbsp;·&nbsp;
  <a href="docs/quickstart.md"><b>Seu primeiro Team</b></a>
</p>

https://github.com/user-attachments/assets/51a00436-e6e1-4e79-acb8-fe3a143a3df4

<a id="get-started"></a>

## Primeiros passos

<a id="install-with-a-coding-agent"></a>

Use suas próprias CLIs de agentes de programação, suas contas e seu acesso a modelos. Escolha como quer instalar o AgentsCommander.

### 1. Instalar com npm

Requer Node.js 18 ou mais recente e npm. Execute:

```bash
npm install -g --allow-scripts=@mblua/agentscommander @mblua/agentscommander@latest
```

Depois, inicie o aplicativo:

```bash
agentscommander
```

Consulte o [guia do npm](npm/README.md) para saber quais plataformas são compatíveis, como verificar a instalação e como preservar sua configuração ao atualizar.

### 2. Instalar com winget no Windows

```powershell
winget install --id mblua.AgentsCommander --exact --source winget
```

### 3. Pedir ao seu agente de programação

Cole isto no agente de programação que você já usa:

```text
Install the stable version of AgentsCommander with npm install -g --allow-scripts=@mblua/agentscommander @mblua/agentscommander@latest.
Verify that it works, tell me how to launch it, and explain the basic concepts used by AgentsCommander: Agents-Matrix, Teams, and Rooms.
```

Prefere baixar uma versão publicada? Consulte o [GitHub Releases](https://github.com/mblua/AgentsCommander/releases/latest) e o [guia de instalação](docs/install-with-agent.md) para encontrar o arquivo certo e as etapas de verificação. No macOS, a instalação é feita pelo npm.

**Compatibilidade com plataformas:** o Windows é a principal plataforma compatível. O Linux tem cobertura de testes média; o macOS usa o npm e tem cobertura de testes muito baixa. Confira os [detalhes de cada plataforma](#platform-support) antes de instalar. Antes de atualizar uma instalação existente, siga as [orientações de backup da configuração](npm/README.md#resolve-versions-and-preserve-configuration).

## Sua experiência deve acompanhar você na próxima tarefa

Uma sessão útil deixa mais do que código: um papel mais claro, uma skill testada, um erro registrado ou uma forma melhor de delegar. Guarde essas lições em arquivos que você possa revisar e melhorar e leve essa configuração para a próxima tarefa.

**O AgentsCommander é um espaço de experimentação e um meta-harness de código aberto para agentes de programação.** Seus agentes mantêm as próprias ferramentas e são executados em terminais reais. O AgentsCommander acrescenta o espaço de trabalho ao redor deles: papéis, skills, Teams reutilizáveis, Rooms e uma coordenação que você pode inspecionar.

Comece com um agente configurado do seu jeito ou monte um Team com um orquestrador e os especialistas que escolher. Você fornece suas CLIs, suas contas e seu acesso a modelos.

## Criar → Usar → Aprimorar → Reutilizar

1. **Crie sua configuração.** Defina os agentes, seus papéis e suas skills. Use um agente no dia a dia ou agrupe vários em um Team.
2. **Use-a em trabalho real.** Ative um Team como Room, dê uma tarefa ao orquestrador e acompanhe os terminais e as mensagens. Abra outra Room para outra tarefa.
3. **Aprimore-a com base em evidências.** Revise mensagens, erros registrados, planos, notas, testes e diffs. Você pode fazer isso por conta própria ou preparar uma equipe de agentes para essa revisão.
4. **Reutilize o que funciona.** Melhore os papéis, as skills e as instruções que você mantém, versione a configuração reutilizável e leve-a para a próxima tarefa.

Você decide o que registrar e melhorar. Esse fluxo de trabalho preserva o conhecimento explícito em arquivos; ele não treina modelos automaticamente nem garante resultados melhores.

## Comece com um agente. Faça seu próprio ecossistema crescer.

- **Individual:** dê a um agente um papel e as skills de que ele precisa. Continue aprimorando a configuração dele à medida que descobre o que funciona.
- **Teams:** defina uma única vez um orquestrador e agentes especialistas. Ative o Team como uma Room para cada tarefa, com suas próprias réplicas de agentes e clones de repositórios.
- **Várias Rooms:** execute tarefas independentes em espaços de trabalho separados e conduza os orquestradores delas a partir do Root Agent.

Papéis, skills, mensagens, erros registrados, planos e notas são arquivos de texto simples que você pode inspecionar com ferramentas comuns de desenvolvimento. Compartilhe a configuração revisada pelo Git; mantenha separados as credenciais e o estado de execução local de cada máquina. Nem todo arquivo de execução deve ficar sob controle de versão.

## O harness ao redor dos seus agentes de programação

- **Terminais reais, CLIs reais.** Claude Code, Codex, Antigravity e Pi têm integrações dedicadas. Outras CLIs baseadas em shell, incluindo o OpenCode, podem ser usadas por meio de agentes personalizados; nem todos os recursos de integração estão disponíveis para comandos personalizados.
- **Delegação que você pode inspecionar.** Os orquestradores enviam briefs e reúnem as respostas como mensagens Markdown com data e hora, gravadas em disco.
- **Espaços de trabalho separados para tarefas separadas.** As Rooms têm seus próprios clones de repositórios e seu próprio estado de trabalho. As restrições de escrita dos agentes são instruções, não um sandbox de segurança que imponha seu cumprimento.
- **Retome o trabalho a partir de um estado explícito.** As Rooms preservam arquivos e mensagens. CLIs compatíveis também podem usar uma passagem de contexto por escrito e uma limpeza de contexto sem garantia de sucesso (best-effort); wrappers não compatíveis podem não oferecer suporte a esse fluxo.
- **Experimente com sua configuração.** Execute novamente um brief com diferentes papéis, skills ou perfis de CLI e depois inspecione por conta própria os testes, os diffs, as mensagens e a saída do terminal.
- **Mantenha o trabalho visível.** Acompanhe os terminais dos agentes e os estados das sessões em uma única janela no desktop. Se quiser, conecte o Telegram para atualizações, respostas e imagens.
- **Estado local do projeto, sem telemetria.** Consulte o [contrato de armazenamento e backup](https://github.com/mblua/AgentsCommander/issues/1118) antes de mover ou excluir o estado do aplicativo, e consulte a página de [Privacidade](PRIVACY.md) para conhecer os serviços externos opcionais.

<a id="60-second-quickstart"></a>

## Início rápido: seu primeiro Team

1. **Instale e inicie** o AgentsCommander usando [npm ou seu agente de programação](#get-started) e abra o aplicativo.
2. **Abra um projeto**: clique em `New Project` na barra lateral e selecione uma pasta vazia. O AC cria ali um Project AC Root (`.ac/`).
3. **Crie um Team**: adicione um orquestrador e um agente de trabalho, cada um com um prompt de papel. [Teams e Rooms](docs/agents/teams-and-workgroups.md) explica o processo passo a passo.
4. **Inicie o orquestrador**: escolha Claude Code, Codex, Antigravity, Pi ou OpenCode no menu suspenso. Peça que ele envie uma mensagem de saudação ao agente de trabalho. O terminal desse agente recebe uma notificação de arquivo e responde em tempo real.

Guia completo: [`docs/quickstart.md`](docs/quickstart.md).

## O que você vai criar?

Use seu ecossistema para desenvolver funcionalidades, fazer revisões independentes, coordenar refatorações, pesquisar ou executar tarefas de longa duração com acompanhamento pelo celular. Monte equipes diferentes para trabalhos diferentes e aprimore-as com base nas evidências do trabalho realizado.

Veja as [receitas de fluxos de trabalho](docs/use-cases.md) ou compartilhe sua própria configuração com a comunidade.

## Princípios de design

Nada disso é por acaso.

- **Começar com arquivos e CLIs.** O AgentsCommander mantém o fluxo de trabalho principal em arquivos de texto simples e sessões de terminal reais.
- **Configuração é código-fonte.** A configuração canônica de agentes, Teams e Loops fica em arquivos Markdown, JSON e TOML de texto simples na árvore `.ac/` de cada projeto. Faça commit desses arquivos compartilhados e revise-os como código. O estado de execução e o estado local de cada máquina ignorados pelo Git (Rooms, estado dos Loops e configurações locais do projeto) também podem ficar em `.ac/`; mantenha-os separados da configuração versionada.
- **Arquivos antes de bancos de dados.** A configuração compartilhada e as mensagens entre agentes usam arquivos de texto simples, fáceis de inspecionar e depurar. Bancos de dados podem ser introduzidos em caminhos de execução nos quais o desempenho é crítico, sem esconder como um Team é definido ou como seus agentes se coordenam.
- **Um agente = um diretório.** Um agente é definido por um arquivo `CLAUDE.md` (ou um arquivo equivalente de prompt de papel) dentro do próprio diretório. É proibido ter vários prompts de papel no mesmo diretório ou em seus subdiretórios. Os agentes de programação presumem que todo o conteúdo do diretório de trabalho é contexto relevante; se dois prompts de papel coexistissem, um agente poderia ler o papel de outro e vazar contexto.

## Documentação

- [Guia de instalação](docs/install-with-agent.md): download de versões publicadas, compatibilidade com plataformas, verificação e reversão
- [Guia do npm](npm/README.md): instalação do pacote, inicialização e atualizações
- [Início rápido](docs/quickstart.md): do aplicativo instalado ao primeiro agente em execução
- [Conceitos](docs/concepts.md): agente, Team, Room, orquestrador, brief
- [Teams e Rooms](docs/agents/teams-and-workgroups.md): orquestradores, membros, briefs, troca de mensagens
- [Recursos](docs/features/): [perfis de agentes de programação](docs/features/coding-agent-profiles.md), [encerramento automático de sessões](docs/features/session-auto-close.md), [semente de configuração (config seed)](docs/features/config-seed.md), [manifesto de sementes (seed manifest)](docs/features/seed-manifest.md), [agentes de programação em contêineres](docs/features/container-coding-agents.md), ponte com o Telegram com envio de imagens e capturas de tela, voz para texto, instâncias portáteis
- [Referência](docs/reference/): CLI completa, esquema do `settings.json`, arquitetura, filtragem de logs
- [Roteiro](ROADMAP.md) · [Registro de alterações](CHANGELOG.md) · [Guia de estilo da documentação](docs/style-guide.md)

<a id="platform-support"></a>

## Compatibilidade com plataformas

| Plataforma | Arquitetura nativa | Status |
|---|---|---|
| **Windows 10 1809+ / Windows 11** | x86_64 / AMD64 | Totalmente compatível; principal plataforma de desenvolvimento e validação de versões. |
| **Linux** | x86_64 / AMD64 | Compatível, com cobertura de testes média; alguns recursos não foram testados ou não são compatíveis, portanto é de se esperar que você encontre alguns problemas. Confirme a limitação antes de instalar. |
| **macOS** | Qualquer uma | Compatível somente via npm, com cobertura de testes muito baixa; erros são esperados. |
| **Outras combinações** | Qualquer uma | Não compatíveis; não substitua os arquivos por outros nem use emulação como alternativa de instalação. |

A presença de um artefato em uma versão não é uma promessa de compatibilidade. O [guia de instalação canônico](docs/install-with-agent.md) define os requisitos operacionais e lista os recursos verificados exclusivos do Windows.

## Confiança

O AgentsCommander não coleta telemetria, dados analíticos nem dados de uso. Os recursos opcionais (Telegram Bridge, Voice-to-Text e a classificação do Jev para [Rooms cogerenciadas](docs/features/co-managed-rooms.md), que envia o texto capturado dos agentes somente quando o interruptor global `coManagedEnabled`, desativado por padrão enquanto está em desenvolvimento, está ativado, a opção de uma Room está ativada e há uma chave do Jev configurada) transmitem dados a serviços externos somente quando você os ativa; consulte [`PRIVACY.md`](PRIVACY.md).

## Comunidade

- **Converse sobre configurações e compartilhe o que aprender**: entre no [Discord oficial](https://discord.gg/EcwW5KvDCy).
- **Assista a vídeos**: [Mariano Blua no YouTube](https://www.youtube.com/@marianoblua).
- **Perguntas, ideias e demonstrações**: [GitHub Discussions](https://github.com/mblua/AgentsCommander/discussions).
- **Relatos de bugs e solicitações de recursos**: [GitHub Issues](https://github.com/mblua/AgentsCommander/issues).
- **Próximos passos**: [`ROADMAP.md`](ROADMAP.md).

### Ajude a ampliar a compatibilidade com Linux e macOS

O Linux é compatível, com cobertura de testes média, e o macOS é compatível via npm, com cobertura de testes muito baixa. Os dois níveis de compatibilidade precisam de relatos que permitam transformar lacunas em correções. Se algo não funcionar como deveria em uma dessas plataformas, abra uma [issue no GitHub](https://github.com/mblua/AgentsCommander/issues) reproduzível com a versão do seu sistema operacional, a arquitetura nativa, a versão do AgentsCommander ou o arquivo exato da versão publicada, as etapas exatas, o resultado esperado, o resultado obtido e os logs relevantes sem dados sensíveis. Quem quiser contribuir pode seguir o [`CONTRIBUTING.md`](CONTRIBUTING.md); o [guia de instalação](docs/install-with-agent.md#help-extend-linux-and-macos-support) tem um modelo de relato que pode ser copiado.

## Como contribuir

Consulte o [`CONTRIBUTING.md`](CONTRIBUTING.md): nomes de branches, build local, configuração do filtro de logs e guia de estilo da documentação.

## Agradecimentos

O AgentsCommander se apoia no trabalho de:

- **[@msitarzewski/agency-agents](https://github.com/msitarzewski/agency-agents)**: biblioteca comunitária de modelos de papéis para agentes. O AC pode baixar um cache explícito para uso offline com `agency-templates update`; a inicialização normal e a navegação pelos papéis nunca acessam a rede. Muito obrigado a quem mantém o projeto por conservá-lo aberto.

Também: Tauri, SolidJS, xterm.js, portable-pty, axum e tokio; a camada de ferramentas sem a qual este aplicativo seria impossível.

## Autor

Mariano é apaixonado por desenvolvimento de software, IA e blockchain. Encara o mundo com profunda curiosidade, sempre maravilhado com a vida e o universo. Acima de tudo, é pai, e essa continua sendo a parte mais maravilhosa da sua vida.

**Mariano Blua**: [GitHub](https://github.com/mblua) · [LinkedIn](https://www.linkedin.com/in/mariano-blua/) · [X](https://x.com/MarianoBlua)

## Licença

[MIT](LICENSE)
