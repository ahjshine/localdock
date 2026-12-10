# Test results: 2026-12-09, Windows 11 Pro 26200

## Unit tests (`cargo test`): 14 passed, 0 failed

These cover .env parsing, moving a corrupt config aside, input validation, ANSI stripping, secret redaction (`KEY=`, JSON `"token":`, `Bearer`, `scheme://user:pass@`), crash explanations, port defaults in source code, compose port mappings, bind scope, HTTP status parsing, reading the real OS TCP listener table (finds its own socket and PID), resolving `.cmd` shims while skipping extensionless bash scripts, and telling External apart from port conflicts.

## Live end-to-end tests (release build, driven over the WebView2 DevTools protocol)

Test servers (`node server.js <mode>`) ran alongside one real project.

| Scenario | Result |
|---|---|
| Start a project with `/health` check | ✅ Starting → Running once the port opened and `/health` returned 200 |
| Reachable from the LAN (0.0.0.0 binding) | ✅ `curl http://192.168.1.52:7301/` returned 200 |
| Localhost-only binding (`HOST=127.0.0.1`) | ✅ Flagged `bind=localhost`. A LAN request timed out, as expected, and the UI shows guidance |
| Crash with `restartOnCrash` | ✅ Restarted 3 times, then stopped at Error with the explanation "A service this project depends on… refused the connection" |
| Missing command | ✅ Setup needed: "“definitely-missing-tool” was not found…" |
| Port held by an unrelated process (python.exe) | ✅ Port conflict, naming the process and PID, with no option to kill it |
| Port held by an outside `node.exe` | ✅ External. Stopping with a wrong PID was refused ("no longer owns port"); the confirmed stop ended it |
| Graceful stop | ✅ The child received Ctrl+Break (`got SIGBREAK, shutting down gracefully`) and exited with code 0 |
| Process tree cleanup | ✅ The grandchild process was gone after stop |
| Duplicate start | ✅ A second `start` was ignored while running |
| Restart | ✅ New PID, back to Running |
| Secret redaction in logs | ✅ `DB_PASSWORD=hunter2` was shown as `DB_PASSWORD=•••` |
| Live log streaming to the manager window | ✅ |
| Real project: Nextrac Admin Backend | ✅ Running in about 3 s, connected to Postgres, bound to all interfaces, answered over the LAN. Stopped right away because it starts schedulers |
| Quit with "stop on exit" | ✅ All managed ports closed after Quit |
| Persistence across restart | ✅ Projects, pin state and scan folders reloaded |
| Single instance | ✅ A second launch showed the existing popup; one process |
| Start with Windows | ✅ HKCU `Run` key added and removed |
| Manager window | ✅ Opens the requested view and is reused when already open (two bugs found and fixed, see below) |
| Idle resources | `localdock.exe` 29 MB working set; WebView2 adds about 159 MB private memory. 0.03 s CPU over 20 s idle |

## Bugs found and fixed during testing
1. Opening the manager window from the popup deadlocked the app (WebView2 window created inside a synchronous command). Window creation now runs on a separate thread.
2. The manager window ignored the view it was asked to open (the URL fragment was lost). The view is now handed over through a `take_view` command.
3. Any process on a project's port was reported as "External". It is now External only when the runtime matches (for example node.exe for Node projects). Anything else is a port conflict and is never offered for termination.

## Verified by the user
- **Clicking the tray icon with a real mouse.** The popup opens next to the tray icon (confirmed 2026-12-09).

## Not verified
- **A live network change** (switching Wi-Fi or plugging in Ethernet). The app reacts to `NotifyIpInterfaceChange` plus a 4 s heartbeat, but no adapter was toggled during testing.
- **Non-Node detectors** (Django, FastAPI, Flask, Spring, ASP.NET, Go, Rust, Laravel, Compose). They are implemented but untested, because no such projects or runtimes exist on this PC.
- **Installing from the `.msi` and `setup.exe`.** Both were built; neither was run.
