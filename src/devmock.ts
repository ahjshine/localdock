// Dev-only: lets the UI render in a plain browser (`pnpm dev`, then open /?w=popup or /?w=manager#settings)
// with sample data, for design work without the native shell. Stripped from production builds.
if (import.meta.env.DEV && !("__TAURI_INTERNALS__" in window)) {
  const label = new URLSearchParams(location.search).get("w") ?? "popup";
  const now = Date.now();
  const base = { cwd: "", host: "", envFile: "", env: {}, runtimePath: "", healthUrl: "", autoStart: false, restartOnCrash: false, notes: [], language: "Node.js", managed: false, listening: false, bind: "none", pid: null, startedAt: null, listenerPid: null, externalName: null, message: "", pinned: false };
  const p = (o: Record<string, unknown>) => ({ ...base, ...o, localUrl: o.port ? `http://localhost:${o.port}` : null, lanUrl: o.port ? `http://192.168.1.105:${o.port}` : null });
  const snap = {
    running: 3,
    configError: null,
    settings: { stopOnExit: true, scanRoots: ["D:\\projects"], startTimeoutSecs: 90, preferredInterface: "" },
    network: { ip: "192.168.1.105", interface: { name: "Wi-Fi", ip: "192.168.1.105", kind: "wifi" }, interfaces: [{ name: "Wi-Fi", ip: "192.168.1.105", kind: "wifi" }, { name: "vEthernet (WSL)", ip: "172.20.0.1", kind: "other" }] },
    projects: [
      p({ id: "1", name: "Merchant Api", framework: "Fastify", dir: "D:\\projects\\appforstore\\merchant-api", command: "pnpm", args: ["run", "dev"], port: 4100, status: "running", managed: true, pid: 18244, startedAt: now - 3_720_000, listening: true, bind: "all", pinned: true }),
      p({ id: "2", name: "Platform Api", framework: "Fastify", dir: "D:\\projects\\appforstore\\platform\\api", command: "npm", args: ["run", "dev"], port: 4000, status: "starting", managed: true, pid: 9120, startedAt: now - 4000 }),
      p({ id: "3", name: "Nextrac Admin Backend", framework: "Express", dir: "D:\\projects\\nextrac-crm\\nextrac-admin-backend", command: "npm", args: ["run", "dev"], port: 5010, status: "error", message: "A service this project depends on (often a database or Redis) refused the connection. Is it running? (exit code 1)" }),
      p({ id: "4", name: "Nextrac Superadmin Backend", framework: "Express", dir: "D:\\x", command: "npm", args: ["run", "dev"], port: 5020, status: "external", listening: true, bind: "localhost", listenerPid: 4432, externalName: "node.exe", message: "Running outside LocalDock (node.exe, PID 4432)" }),
      p({ id: "5", name: "Print Shop Management Api", framework: "Express", dir: "D:\\x", command: "npm", args: ["run", "dev"], port: 3000, status: "configRequired", message: "Dependencies aren't installed (no node_modules). Run \u201cnpm install\u201d in D:\\projects\\bahetiprintworld\\print-shop-management-backend first." }),
      p({ id: "6", name: "Inventory API", language: "Python", framework: "FastAPI", dir: "D:\\x", command: "python", args: [], port: 8000, status: "stopped" }),
      p({ id: "7", name: "Ats Setup", framework: "Express", dir: "D:\\x", command: "npm", args: [], port: 8001, status: "portConflict", message: "Port 8001 is already used by java.exe (PID 7788). Stop it or change this project's port." }),
    ],
  };
  const logs = [
    { ts: now - 5000, stream: "sys", text: "$ pnpm run dev   (in D:\\projects\\appforstore\\merchant-api)" },
    { ts: now - 4000, stream: "out", text: "> merchant-api@1.0.0 dev" },
    { ts: now - 3000, stream: "out", text: "Server listening at http://0.0.0.0:4100" },
    { ts: now - 2000, stream: "err", text: "(node:1234) Warning: deprecated option used" },
    { ts: now - 1000, stream: "err", text: "Error: connect ECONNREFUSED 127.0.0.1:5432" },
    { ts: now, stream: "sys", text: "Ready on port 4100" },
  ];
  let cb = 0;
  (window as any).__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label }, currentWebview: { windowLabel: label, label } },
    transformCallback: () => ++cb,
    unregisterCallback: () => {},
    invoke: async (cmd: string) => {
      if (cmd === "get_state" || cmd === "refresh") return snap;
      if (cmd === "get_logs") return logs;
      if (cmd === "plugin:event|listen") return ++cb;
      if (cmd === "plugin:autostart|is_enabled") return true;
      console.log("[devmock]", cmd);
      return null;
    },
  };
  (window as any).__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
}
export {};
