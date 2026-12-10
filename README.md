# LocalDock

A Windows system-tray control center for local backend projects. Click the tray icon to see every registered backend with a live on/off switch, its status, port, uptime, and localhost and LAN URLs. You don't have to open terminals or remember IPs and ports.

![popup](docs/popup.png)

## Install

- **Installer (recommended):** run `release/LocalDock_1.0.0_x64-setup.exe`. It installs for the current user, and administrator rights aren't needed. An `.msi` is included for managed deployment.
- **Portable:** `release/LocalDock.exe` runs as-is. It needs the WebView2 runtime, which ships with Windows 10 and 11.

LocalDock starts in the tray. Turn on **Start with Windows** in the tray menu or in Settings.

## Using it

| Where | What |
|---|---|
| Tray left-click | Compact popup with the LAN IP (copyable), the project list with switches, and Start all / Stop all. `Esc` or clicking outside closes it. `Ctrl+F` searches. |
| Click a project row | Shows local and network URLs (copy or open), PID, uptime, the reason for any error, and actions: restart, logs, folder, edit, pin. |
| Tray right-click | Open, Manage Projects, Start All, Stop All, Start with Windows, Settings, Quit. |
| Manager window | **Projects** (reorder, edit, remove), **Discover** (scan folders), **Settings**, and per-project **Logs** (live, filterable, copy, export, clear). |

**Statuses:** Stopped, Starting, Running, Stopping, Restarting, Error (with an explanation), Port in use (another program holds the port), Setup needed (missing command, missing `node_modules`, or missing env file), and External (the project is already running, started outside LocalDock).

The switch reflects the real process and port state, not a saved preference. Turning off an External project asks first, then stops only the process that currently owns that port.

### LAN access

The network URL uses the adapter with the default route; you can pick another in Settings. Each project row warns when the server is bound to `127.0.0.1`. To expose a project on your Wi-Fi, set **Host binding** to `0.0.0.0`; LocalDock passes it to the project as `HOST`, which works when the project reads `HOST`. LocalDock never changes firewall rules, router settings or port forwarding. Settings lists the troubleshooting steps: firewall prompt, Private network profile, AP isolation, VPN.

## Building from source

You need Node 20+, pnpm, Rust (stable, MSVC), and Visual Studio Build Tools with the C++ workload.

```powershell
pnpm install
pnpm tauri build            # exe + NSIS + MSI in <target>\release\bundle
pnpm tauri dev              # run with hot reload
cd src-tauri; cargo test    # unit tests
```

If the checkout path is very long, the MSVC linker fails with `LNK1104`. Point Cargo's output at a short folder first, for example `$env:CARGO_TARGET_DIR = "C:\b\localdock"`.

To work on the UI only, run `pnpm dev`. `src/devmock.ts` fakes the native side with sample data, so you can open `http://localhost:1420/?w=popup` or `?w=manager#settings` in any browser. The mock is stripped from production builds.

To get a discovery report without the UI, run `LocalDock.exe --discover D:\projects --out report.json`.

## Architecture

```
src-tauri/src/
  lib.rs        tray, popup positioning, manager window, Tauri commands
  engine.rs     lifecycle state machine, readiness/health, monitor loop, snapshots
  winproc.rs    Win32: job objects (process-tree ownership), Ctrl+Break graceful stop
  net.rs        LAN IP + adapters, TCP listener table (port→PID+bind addr), HTTP health probe, change events
  discovery.rs  read-only project detection (Node, Python, Go, Rust, Java, .NET, PHP, Compose)
  config.rs     registry + settings, atomic JSON persistence
  logs.rs       ANSI strip, secret redaction, failure explanations
src/
  Popup.tsx     tray popup        Manager.tsx  projects / edit / logs / discover / settings
  ui.tsx        shadcn-style primitives (Switch, Button, StatusLabel…)   api.ts  typed commands
```

### Key decisions

- **Tauri 2 + Rust instead of Electron.** The exe is 4 MB, the installer 1.5 MB, the native process is about 29 MB, and Win32 APIs are called directly. The manager window is created on demand and destroyed on close, so idle cost is the tray plus one hidden popup.
- **Job objects for ownership.** Each project's process tree lives in its own job object. Stopping a project ends exactly that tree, never "whatever is on the port". With *stop on exit* enabled, the OS kills the jobs even if LocalDock crashes, so no orphaned servers are left behind.
- **Graceful stop first.** Projects are started in their own process group, so LocalDock sends Ctrl+Break, waits 5 s, then terminates the job. Node, Python, Go and docker compose treat Ctrl+Break as an interrupt.
- **No shell.** Commands are a program plus an argument array, resolved on PATH (`.exe`/`.cmd`/`.bat` only). Rust's standard library escapes arguments to `.cmd` shims or refuses unsafe ones, which closes off command injection.
- **The OS is the source of truth.** Status comes from the job object (is it alive?) and from `GetExtendedTcpTable` (who listens on the port, and on which address). The PID-to-port mapping separates managed, external (same runtime) and conflicting (different program) processes, and the bind address drives the LAN indicator.
- **Event-driven, not polling.** Process exit is detected by a waiting thread, logs stream from reader threads, and network changes arrive through `NotifyIpInterfaceChange`. A cheap 4 s heartbeat (600 ms while something is starting or stopping) catches outside changes.
- **Minimal dependencies.** Besides Tauri and its official plugins (autostart, single-instance, dialog, opener), the Rust side uses only serde and windows-sys; the frontend uses only React and lucide. shadcn components are written by hand because the CLI and Radix would have added weight without benefit here.

### Design notes

The design follows the Apple HIG skill and shadcn conventions: 13 px Segoe UI text, controls of at least 28 px, semantic color tokens that follow the system light or dark theme (there is no in-app theme switch), statuses shown as a dot plus a text label (never color alone), contrast of at least 4.5:1, focus rings, `prefers-reduced-motion` respected, and short, cancellable motion. The popup is 400 × 580 logical px and positions itself next to the tray on any taskbar edge, at any DPI.

### Security

- Discovery and config are treated as untrusted. Input is validated at the command boundary (absolute existing folder, no control characters, valid port and health URL).
- Discovery never runs anything and only reads `PORT` and `HOST` from `.env` files.
- Logs are redacted (passwords, tokens, API keys, bearer tokens, URL credentials) and capped at 3000 lines per project.
- `open_url` accepts only http(s) URLs. Folder opening is limited to registered project folders.
- Removing a project deletes only its registry entry. Project files are never written to.
- No admin rights, firewall changes or network exposure beyond what a project already does.
- The config is written atomically (temp file, then rename). A corrupt file is renamed to `config.corrupt-<ts>.json`, never overwritten, and a notice appears in the popup.

## Configuration file

`%APPDATA%\com.localdock.app\config.json` holds projects (name, folder, command, arguments, port, host, env file, extra env, runtime path, health check, auto-start, restart-on-crash, pinned) and settings (stop on exit, scan folders, startup timeout, preferred interface). `initial-registry.json` is the registry this project shipped with.

## Known limitations

- Windows only.
- WebView2 is the largest cost: about 150 MB private memory across its helper processes while the popup is loaded.
- Graceful stop relies on Ctrl+Break. Programs that ignore it are terminated after 5 s.
- When a nodemon-style watcher was started outside LocalDock, "stop external" ends the process holding the port; the outside watcher may restart it.
- A process forked within microseconds of launch could escape the job object. Upgrading to `CREATE_SUSPENDED` would close that gap if it ever matters.
- For Go, Rust and .NET, processes on the port count as External, because their exe names can't be predicted.
- Values in "extra environment variables" are stored in plain text in the config file. Use an env file for secrets.
- See `TEST_RESULTS.md` for what was and wasn't verified live.
