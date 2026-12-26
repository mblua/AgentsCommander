# Quickstart

For developers who want to get a team of coding agents running on a real repo in under 10 minutes.

By the end of this guide you will have AgentsCommander installed, an AC project pointing at one of your repos, a Team with two agents, and an orchestrator that delegates a task to a worker through a markdown message.

## Prerequisites

- A host covered by the [platform support policy](install-with-agent.md#support-gates). Windows 10 1809+ or Windows 11 on x86_64/AMD64 is fully supported. Linux x86_64/AMD64 is supported with medium test coverage — expect some turbulence — and requires explicit confirmation before installation. macOS is supported via npm only, with very low test coverage, so expect errors.
- At least one supported coding-agent CLI (Claude Code, Codex, Antigravity, or Pi) installed and authenticated as its CLI requires. See [Installing the coding-agent CLIs](integrations/coding-agents.md#installing-the-clis) for the exact upstream links and Pi install commands. You can install more than one; AC lets you pick per agent.
- Node.js 18+ and npm only if you choose the npm route; on macOS it is the only supported route.
- Git installed.
- A repo you want the agents to work on (it can be empty).

You do **not** need Rust to run AgentsCommander. Rust is only needed if you want to build from source — see [`CONTRIBUTING.md`](../CONTRIBUTING.md).

## 1. Install AgentsCommander

Use the copyable [install-with-a-Coding-Agent prompt](../README.md#install-with-a-coding-agent). It asks your coding agent to install the stable version through npm, verify that it works, tell you how to launch it, and explain Agents-Matrix, Teams, and Rooms.

Follow the launch instructions your coding agent provides. For a detailed installation procedure, including platform gates, checksum verification, and rollback, see the optional [installation guide](install-with-agent.md).

## 2. Open or create an AC project

An **AC project** is a folder with a Project AC Root (`.ac/`) inside. AC stores agents, teams, and messaging here so the whole project is portable and version-controllable. The repository that versions `.ac/` is the [Agents config repo](glossary.md#agents-config-repo): giving `.ac/` a repository of its own is the recommended layout, and tracking it inside a [work repo](glossary.md#work-repo) also works.

In the sidebar, click **New Project** and point at any folder, empty or an existing repo. AC creates `.ac/` with a sensible `.gitignore` and registers the project in your sidebar.

> CLI equivalent: `agentscommander new-project /path/to/folder`

## 3. Create your first Team

A **Team** is one orchestrator plus one or more worker agents working toward a shared goal. Create the two agents first, then a Team that links them.

**Install the role templates once.** On a new install the role-template picker is empty and shows "Agents Agency templates are not installed". Click **Install templates** in the New Agent dialog, or run `agentscommander agency-templates update`. Both download the template catalog from the network; see [Role-template picker](integrations/coding-agents.md#role-template-picker).

1. Right-click your project in the sidebar, or the **Agents** header under it, and choose **New Agent**. Set **Name** to `tech-lead`, pick the *Agents Orchestrator* template, and click **Create**.
2. Open **New Agent** again. Set **Name** to `dev-rust`, pick the *Senior Developer* template, and click **Create**.
3. Right-click your project, or the **Teams** header under it, and choose **New Team**. The dialog has three steps:
   1. **Team name** — for example `feature-x`.
   2. **Agents** — select `tech-lead` and `dev-rust`, then tick **Coord** next to `tech-lead` to make it the orchestrator.
   3. **Repositories (optional)** — add the URLs of the repos the team works on. When you open a room for this team, AC clones each one into the room as a `repo-*` folder. You can skip this and add repos later by editing the team.

   Click **Create**.

AC creates the agent matrices `.ac/_agent_tech-lead/` and `.ac/_agent_dev-rust/` in steps 1 and 2, and the team definition `.ac/_team_feature-x/` in step 3.

> CLI equivalent:
>
> ```bash
> agentscommander agency-templates update
> agentscommander create-agent-matrix --project <project> --name tech-lead \
>   --description "Orchestrator" --role-template agency:specialized-agents-orchestrator
> agentscommander create-agent-matrix --project <project> --name dev-rust \
>   --description "Worker" --role-template agency:engineering-engineering-senior-developer
> agentscommander team create --project <project> --team feature-x \
>   --coordinator tech-lead --agent dev-rust --repo https://github.com/org/repo.git
> ```
>
> `--project` is the project folder name as registered in AC, not a path.

## 4. Write a brief and launch the orchestrator

Activate the team for a task and give the room a title. AC creates `.ac/room-01-<team-name>/`, including `TASK.md`, `messaging/`, and each `__agent_<name>/` replica. Open the new `TASK.md` and write what you want the team to do. One paragraph is enough; the orchestrator will expand it.

Click the orchestrator's session in the sidebar. AC opens a real terminal and prompts you to pick a coding agent (Claude Code, Codex, Antigravity, or Pi). Pick one. AC launches the agent in the orchestrator's directory with the role and brief already loaded.

## 5. Watch the agents exchange a message

Ask the orchestrator something like:

> "Send a hello message to `<project>:room-01-feature-x/dev-rust` and ask them to confirm the role they have."

The orchestrator will write a markdown file to `.ac/room-01-feature-x/messaging/` and run `agentscommander send --to <peer> --send <filename> --mode wake`. In a second or two you will see the worker's session activate, read the file, and reply by writing its own message back.

That's the loop. Every message is a file you can `cat`, `git diff`, and audit.

## Next steps

- [Concepts](concepts.md) — the vocabulary (agent, team, room, orchestrator, brief).
- [Teams and rooms](agents/teams-and-workgroups.md) — orchestrator authority, brief writing, recovery.
- [Inter-agent messaging](agents/inter-agent-messaging.md) — the file protocol and the `send` CLI.
- [Feature index](features/README.md): every feature page, grouped by what it does.
- [Context tracking](features/context-tracking.md) — set up each coding agent so the `CTX` badge shows a reading.
- [Use cases](use-cases.md) — recipes other people are running.
- [Troubleshooting](troubleshooting.md) — when something does not work.
- [Install and rollback](install-with-agent.md) — platform gates, checksum verification, secondary routes, and uninstall guidance.
