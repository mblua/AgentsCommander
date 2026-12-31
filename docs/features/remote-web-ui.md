# Remote web UI

For developers who want AgentsCommander in a browser, on the machine itself or from another device on a network they trust. After this page you can start the embedded server, reach it from a second device, and understand exactly what you are exposing when you do.

AC ships an embedded HTTP and WebSocket server. Turn it on and it serves the AgentsCommander interface to a browser: the same sidebar, the same terminals, over a WebSocket transport instead of the desktop IPC. It is **off by default** and bound to `127.0.0.1`.

## What it does

The server is part of the running app, not a separate process. While it runs, a browser pointed at its address gets the live interface for the sessions that app is managing: the same rows, the same terminal output, the same input.

The listener is the same one described by the `webServer*` settings. It is **not** the [control-plane API](control-plane-api.md), which is a separate opt-in listener with its own port, its own bind address and its own tokens. The two do not configure each other, and turning one on does not turn the other on.

One consequence deserves stating before anything else: **terminal content can contain passwords, tokens, source code, prompts and personal data, and the web server performs no automatic redaction.** Anything a session prints is visible to anyone who can reach and authenticate to the listener.

## Turning it on

The globe button in the sidebar titlebar carries a status dot and opens the web server menu. The button's tooltip tells you the state at a glance:

| Tooltip | State |
|---|---|
| `Web server stopped` | Not listening. |
| `Web server bind failed` | Not listening, because the last start could not bind the configured address. |
| `Web server running on port <n>` | Listening, and this AC instance owns the listener. |
| `Port <n> is in use` | Something is listening on that port, and it is not this instance. |
| `Web server status unavailable` | AC could not read the status. |

The menu repeats the state as `Running`, `Listening`, `Stopped`, `Stopped · bind failed`, `Port in use` or `Unknown`, shows the resolved browser URL without the token (the Tailscale HTTPS or MagicDNS URL when reachable, otherwise the local URL), and gives you the controls: `Start Server` / `Stop Server`, `Restart Server`, a BIND section holding an address chooser and the port editor, `Open in Browser`, and `Copy URL`. `Open in Browser` and `Copy URL` are also available under `Settings -> General -> Network & remote access -> Web Remote Access`.

The toggle follows the running server rather than the setting. Starting writes `webServerEnabled: true` only once the server has actually started, so an attempt that fails in front of you does not leave the server enabled for every future launch; stopping writes `false` immediately. To change that setting without starting or stopping anything, use the `Enable web server` checkbox in Settings.

The question board button also starts it, for the current session only. If the server is off and the configured address is loopback, such as the default `127.0.0.1`, the click starts it and opens the board. The click does not change `webServerEnabled`, so the next launch behaves as before, and it works the same when `settings.50.personal.no-git.json` sets that key to `false`. The server runs until you stop it from the menu or close AC. With any other address the click opens no listener and tells you to start the server from the web server menu. While the server runs with `webServerEnabled` off, the menu shows `Running` and keeps both `Open in Browser` and `Copy URL` disabled. To start the server at every launch, check `Enable web server` in Settings and save.

The port editor validates before saving. A value outside 1 to 65535 is refused with `Port must be 1 to 65535`, and saving a new port restarts a running server so the change takes effect.

**The bind address is edited from the menu**, in the BIND section's ADDR row: see [Bind address](#bind-address) below for what the chooser offers. Give the choice a moment's thought each time, because the bind address is what decides whether anything outside the machine can reach the listener.

## Access over Tailscale (recommended)

Use `tailscale serve` to reach AgentsCommander from another device on your tailnet without widening the bind address or adding firewall rules. AgentsCommander stays bound to `127.0.0.1` (`Localhost only`), Tailscale Serve terminates HTTPS with an automatic tailnet TLS certificate (for example `https://my-machine.tail1234.ts.net`), and AC's browser client automatically connects over `wss:`.

**Prerequisites:**

- Tailscale installed on both devices and signed in to the same tailnet.
- MagicDNS and HTTPS certificates enabled on your tailnet (Tailscale Admin Console -> DNS). If HTTPS certificates are not yet enabled, `tailscale serve` prints a one-time web consent link to turn them on and notes that machine and tailnet names appear in public Certificate Transparency logs.

**Setup:**

1. Keep AC bound to `127.0.0.1` (`Localhost only`) and start the web server on its default or chosen port (for example `8765`).
2. Run once on the host machine, substituting AC's configured web server port:

   ```sh
   tailscale serve --bg 8765
   ```

   `--bg` keeps the rule active across reboots until you turn it off. If HTTPS port `443` is already in use on this machine, pick another HTTPS port, for example `tailscale serve --bg --https=8443 8765`.
   - **Linux:** if `tailscale serve` asks for root privileges, run `sudo tailscale set --operator=$USER` once so your account can manage `tailscale serve` without `sudo`.
   - **macOS:** on the Mac App Store build, invoke `/Applications/Tailscale.app/Contents/MacOS/Tailscale`; on the Standalone build, you can install `/usr/local/bin/tailscale` from Tailscale Settings -> CLI integration.
3. Reopen the web server menu (or `Settings -> General -> Network & remote access -> Web Remote Access`) and click **Copy URL** or **Open in Browser**.

**How AgentsCommander chooses the URL:**

- **Matching HTTPS Serve rule (`Via Tailscale Serve (HTTPS)`):** when Tailscale is running with MagicDNS enabled and an HTTPS root (`/`) `tailscale serve` proxy targets AC's bind and port, AC offers `https://<MagicDNS-name>` (port `443`) or `https://<MagicDNS-name>:<serve-port>`.
- **Direct Tailscale bind (`Via Tailscale (HTTP)`):** when Tailscale is running with MagicDNS enabled, no matching Serve rule exists, and AC is bound to a Tailscale IP or `0.0.0.0` / `::`, AC offers `http://<MagicDNS-name>:<port>`.
- **Fallback to local URL:** in every other case (Tailscale not installed, stopped, MagicDNS disabled, CLI error or timeout, or a loopback/LAN bind without Serve), AC keeps the local URL unchanged. When Tailscale is running with MagicDNS but cannot reach AC, the menu and Web Remote Access settings display `Reach over HTTPS on your tailnet:` with the exact `tailscale serve --bg <port>` command for your configured port (and, if the bind is not `127.0.0.1`, `Switch bind to Localhost only (127.0.0.1) first.`). When Tailscale is unavailable on a `127.0.0.1` bind, the menu shows a brief tip (`Tip: Tailscale Serve can share this port securely on your tailnet.`) instead.

AC runs only read-only Tailscale status checks (`tailscale status --json --peers=false` and `tailscale serve status --json`). It never installs Tailscale, never modifies `tailscale serve`, and never configures `tailscale funnel` (public internet exposure is out of scope).

**Undo safely:**

Run `tailscale serve status` to list active rules and confirm which `--https` port AC uses. Turn off only AgentsCommander's rule:

```sh
tailscale serve --https=443 off
```

Replace `443` with your custom `--https` port if you chose one. Do not use `tailscale serve reset` unless you want to clear **every** `tailscale serve` entry on the machine, including rules belonging to other apps; use `off` to remove a single rule.

**Token warning:**

The URL displayed in the menu and Settings omits the token, while the URL copied by **Copy URL** includes `remoteToken`. Treat that copied URL as a password for your running AC sessions (full terminal view and input): the UI reminds you with `Copied URL includes your access token — treat it like a password.`. Share it only with your own trusted device, and never paste it into tickets, chat, logs, or screenshots.

## Connecting from another device

Read [Web Remote Access on a trusted LAN](../reference/settings.md#web-remote-access-on-a-trusted-lan) before you widen the bind: it carries the firewall and network specifics this page does not repeat. Set the address itself from the menu, as below, rather than through the close-AC-and-edit-JSON cycle that reference still describes.

The shape of it:

1. In the web server menu, open the BIND section's ADDR row and pick the host's real private LAN IPv4 address under `Detected on this machine`, plus the port you chose. A concrete private address is preferred over `All interfaces (0.0.0.0)`, which listens on every adapter.
2. Applying the address restarts the server if it was running and starts it if it was enabled but stopped. If the server is off, start it from the menu afterwards. Neither an app restart nor a JSON edit is needed.
3. If the host firewall blocks the client, add an inbound rule for that TCP port only, scoped to the Private profile, the selected address and port, and the intended client address or subnet.
4. From the second device, browse to the host and port and authenticate.

Two things the reference is explicit about and this page will not soften. **A firewall rule permits reachability; it does not authenticate a user.** And external access is an opt-in that exposes live terminal content to every party that can reach and authenticate to the listener.

## What the browser UI can do

The served page is **the full AgentsCommander UI**: it renders the same sidebar and terminal components you use on the desktop, side by side with a draggable divider, running over a WebSocket transport rather than the Tauri one. It is the same interface, not a reduced view of your sessions. The session-selection event is pinned by a test to carry the same payload on both transports; other events are not covered by that guarantee, and terminal output travels as a binary frame rather than JSON.

What is not there:

- **No desktop titlebar.** The web view has no native window frame, so the sidebar left/right preset appears as a compact toggle anchored to the terminal pane instead.
- **Only the sidebar and the terminal.** The served page renders those two. AC's separate windows, the Resource Monitor, Watchers and the Spec Board, are desktop windows and are not part of the page you are served.

## Authentication

The credential is the per-instance `web-token.txt` file in the [version-selected configuration directory](portable-instances.md#config-directory-rule). It is **separate** from the CLI `master-token.txt` and separate again from control-plane API client tokens; the three are not interchangeable.

All builds (both development and release) enforce token validation unconditionally on static routes, `/ws`, and `/api/sessions`.

Treat that token, and any URL or browser state carrying it, as a password: use it only with a trusted client, and never commit it or paste it into tickets, chat, logs or screenshots.

Obtain and use it through the existing local Web Remote Access flow. **Do not invent a URL parameter or a token-rotation procedure**; the settings reference says this in as many words, and this page will not describe one it cannot point to.

For the wider picture of what an agent and a remote caller can reach, see [Security model](../security.md).

## Settings

| Key | What it controls |
|---|---|
| `webServerEnabled` | Whether AC runs the embedded HTTP and WebSocket server. `false` by default. Set it directly from the `Enable web server` checkbox in Settings; the menu toggle also writes it, `true` once a start has converged and `false` whenever you stop. |
| `webServerPort` | The listening port. The default is platform-specific per binary suffix. Editable from the web server menu. |
| `webServerBind` | The bind address. `"127.0.0.1"` by default. Editable from the web server menu (see below). |

See [Settings reference](../reference/settings.md#web-server-opt-in) for the field types and the LAN procedure.

### Bind address

The titlebar Web Server popover exposes the bind address next to the port
(BIND section, ADDR row). The chooser offers:

- **Localhost only (127.0.0.1)** - reachable from this machine only. This is the
  default.
- **All interfaces (0.0.0.0)** - binds every adapter, so it survives DHCP address
  changes. It also means **any device on your network can reach this server**,
  which gives that device the same control over your sessions that the desktop UI
  has, including sending input to terminals. All builds require the web token,
  and over plain HTTP that token travels in plain text as a URL parameter and is
  observable on the network path. Prefer `Localhost only` unless you
  specifically need LAN access and trust every device on that network.
- Every IPv4 address currently assigned to a network adapter, with its adapter
  name. Virtual and tunnel adapters (WSL, Tailscale, VPNs) are grouped and
  collapsed. Link-local `169.254.*` addresses are not offered.
- A manual IPv4 entry for addresses the detection does not list.

Applying an address restarts the server if it is running, starts it if it is
enabled but stopped (for example after a failed bind), and otherwise only saves.

Web server control is desktop-only. The menu lives in the titlebar, which the
served page does not render at all (see
[What the browser UI can do](#what-the-browser-ui-can-do)), and the globe button
is gated on the desktop webview besides. A browser therefore shows no globe
button, no status line and no bind chooser: change the bind address from the
desktop app.

If the configured address is no longer assigned to any adapter (a common
consequence of a DHCP lease change), the server cannot bind: the popover then
reports `Stopped · bind failed`, explains which address is missing, shows the
verbatim OS error as a secondary line, and the stored address stays listed as
a disabled `Unavailable` row until you pick a current one.

## Troubleshooting

**"The menu says `Port in use` and the server will not start."** Another process, often an older AC instance, holds that port. The menu reports `Port is already in use` when a start attempt hits it. Pick a different port in the editor, or stop whatever owns the current one.

**"I stopped the server and the menu says `Port is still in use`."** The stop completed on AC's side but something is still listening on the port. That is the ambiguous case the status dot shows; check for another instance before reusing the port.

**"The menu says `Web server status unavailable`."** AC could not read the listener status at all, so it reports `Unknown` rather than guessing. Reopen the menu to retry.

**"The menu says `Stopped · bind failed`."** The configured address is not usable on this machine right now, most often because a DHCP lease change took it away. The menu names the address, explains why it cannot bind, and shows the verbatim OS error underneath. Open the BIND section and pick a current address; the stored one stays listed as a disabled `Unavailable` row until you do.

**"The local listener works and the second device cannot reach it."** Re-check, in this order: the selected private address, the port, the network profile, the firewall remote scope, and that both devices are on the same trusted LAN. A listener bound to `127.0.0.1` is not reachable from any other device, by design.

**"I want to stop exposing this."** Turn the server off from the menu and remove the narrowly scoped firewall allowance you added. Leaving the listener off when you do not need it is the recommendation in the settings reference, not an extra precaution.

## See also

- [Security model](../security.md) - what a remote caller can reach and what is out of scope
- [Control-plane API](control-plane-api.md) - the other opt-in listener, for machine clients
- [Settings reference](../reference/settings.md#web-server-opt-in) - the `webServer*` keys and the LAN procedure
