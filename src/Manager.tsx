import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { disable as disableAutostart, enable as enableAutostart, isEnabled as autostartEnabled } from "@tauri-apps/plugin-autostart";
import { ask, open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import {
  ArrowDown, ArrowUp, Check, ChevronDown, Clipboard, Download, Eraser, FileText, FolderOpen, Info, ListTree, Pencil,
  Play, Plus, RotateCw, ScanSearch, Settings as SettingsIcon, Square, Trash2, TriangleAlert,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import {
  api, emptyProject, errText, isOn, joinArgs, splitArgs, useNow, useSnapshot, uptime,
  type Candidate, type LogLine, type Project, type Report, type Settings, type Snapshot, type View,
} from "./api";
import { Button, Checkbox, Field, FrameworkIcon, IconButton, Input, StatusLabel, Switch, cx } from "./ui";

function useRoute() {
  const [route, setRoute] = useState(() => location.hash.slice(1) || "projects");
  useEffect(() => {
    const onHash = () => setRoute(location.hash.slice(1) || "projects");
    window.addEventListener("hashchange", onHash);
    const un = listen<string>("navigate", (e) => { location.hash = e.payload; });
    invoke<string>("take_view").then((v) => { if (v) location.hash = v; }).catch(() => {});
    return () => { window.removeEventListener("hashchange", onHash); un.then((f) => f()); };
  }, []);
  return route;
}
const go = (r: string) => { location.hash = r; };

export default function Manager() {
  const snap = useSnapshot();
  const route = useRoute();
  const [section, arg] = route.split("/");
  if (!snap) return null;

  const nav = [
    { id: "projects", label: "Projects", icon: ListTree, match: ["projects", "edit", "new", "logs"] },
    { id: "discover", label: "Discover", icon: ScanSearch, match: ["discover"] },
    { id: "settings", label: "Settings", icon: SettingsIcon, match: ["settings"] },
  ];

  return (
    <div className="flex h-full">
      <aside className="flex w-[196px] shrink-0 flex-col gap-0.5 border-r border-border bg-surface p-2.5">
        <div className="mb-3 flex items-center gap-2 px-2 pt-1">
          <img src="/icon.png" alt="" className="h-6 w-6" />
          <span className="font-semibold">LocalDock</span>
        </div>
        {nav.map((n) => (
          <button
            key={n.id}
            onClick={() => go(n.id)}
            aria-current={n.match.includes(section) ? "page" : undefined}
            className={cx(
              "flex h-8 items-center gap-2.5 rounded-md px-2.5 text-left transition-colors",
              n.match.includes(section) ? "bg-accent font-medium text-foreground" : "text-muted-foreground hover:bg-accent/70 hover:text-foreground",
            )}
          >
            <n.icon size={15} /> {n.label}
          </button>
        ))}
        <div className="flex-1" />
        <div className="px-2.5 pb-1 text-[11.5px] text-muted-foreground">
          {snap.running} running · {snap.network.ip ?? "offline"}
        </div>
      </aside>
      <main className="min-w-0 flex-1 overflow-y-auto">
        {section === "projects" && <ProjectsView snap={snap} />}
        {section === "new" && <EditView key="new" snap={snap} />}
        {section === "edit" && <EditView key={arg} snap={snap} id={arg} />}
        {section === "logs" && <LogsView key={arg} snap={snap} id={arg} />}
        {section === "discover" && <DiscoverView snap={snap} />}
        {section === "settings" && <SettingsView snap={snap} />}
      </main>
    </div>
  );
}

function Page({ title, subtitle, actions, children }: { title: string; subtitle?: ReactNode; actions?: ReactNode; children: ReactNode }) {
  return (
    <div className="mx-auto max-w-[860px] px-7 py-6">
      <div className="mb-5 flex items-start gap-4">
        <div className="min-w-0 flex-1">
          <h1 className="text-[20px] font-semibold tracking-tight">{title}</h1>
          {subtitle && <p className="mt-0.5 text-muted-foreground">{subtitle}</p>}
        </div>
        <div className="flex shrink-0 gap-2">{actions}</div>
      </div>
      {children}
    </div>
  );
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="mb-6">
      <h2 className="mb-2 text-[12px] font-semibold uppercase tracking-wide text-muted-foreground">{title}</h2>
      <div className="rounded-lg border border-border">{children}</div>
    </section>
  );
}

// ---------------- Projects ----------------

function ProjectsView({ snap }: { snap: Snapshot }) {
  const now = useNow();
  const [err, setErr] = useState("");
  const ids = snap.projects.map((p) => p.id);
  const move = (i: number, d: number) => {
    const next = [...ids];
    const [x] = next.splice(i, 1);
    next.splice(i + d, 0, x);
    api.reorder(next);
  };
  const remove = async (p: View) => {
    if (!(await ask(`Remove \u201c${p.name}\u201d from LocalDock?\n\nOnly the registry entry is removed. No project files are touched.`, { title: "Remove project", kind: "warning", okLabel: "Remove" }))) return;
    try { await api.remove(p.id); } catch (e) { setErr(errText(e)); }
  };
  const toggle = async (p: View, on: boolean) => {
    setErr("");
    try {
      if (p.status === "external") {
        if (p.listenerPid && await ask(`${p.name} was started outside LocalDock (${p.externalName}, PID ${p.listenerPid}). Stop that process tree?`, { title: "Stop external process?", kind: "warning", okLabel: "Stop process" }))
          await api.stopExternal(p.id, p.listenerPid);
      } else await (on ? api.start(p.id) : api.stop(p.id));
    } catch (e) { setErr(`${p.name}: ${errText(e)}`); }
  };

  return (
    <Page
      title="Projects"
      subtitle={`${snap.projects.length} registered · ${snap.running} running`}
      actions={<>
        <Button onClick={() => go("discover")}><ScanSearch size={14} /> Discover</Button>
        <Button variant="primary" onClick={() => go("new")}><Plus size={14} /> Add project</Button>
      </>}
    >
      {err && <Alert>{err}</Alert>}
      {snap.projects.length === 0 ? (
        <div className="rounded-lg border border-dashed border-border p-10 text-center text-muted-foreground">
          No projects yet. <button className="text-info underline-offset-2 hover:underline" onClick={() => go("discover")}>Scan a folder</button> to find them.
        </div>
      ) : (
        <div className="divide-y divide-border rounded-lg border border-border">
          {snap.projects.map((p, i) => (
            <div key={p.id} className="flex items-center gap-3 px-3 py-2.5">
              <FrameworkIcon language={p.language} framework={p.framework} size={32} />
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-2">
                  <span className="truncate font-medium">{p.name}</span>
                  <span className="text-[11.5px] text-muted-foreground">{p.framework}</span>
                </div>
                <div className="flex items-center gap-2.5 text-[12px]">
                  <StatusLabel status={p.status} />
                  {p.port && <span className="font-mono text-muted-foreground">:{p.port}</span>}
                  {p.status === "running" && <span className="text-muted-foreground">{uptime(p.startedAt, now)}</span>}
                  <span className="truncate text-muted-foreground" title={p.dir}>{p.dir}</span>
                </div>
                {["error", "portConflict", "configRequired"].includes(p.status) && p.message && (
                  <div className="mt-0.5 text-[12px] text-bad">{p.message}</div>
                )}
              </div>
              <div className="flex items-center gap-0.5">
                <IconButton label="Move up" disabled={i === 0} onClick={() => move(i, -1)}><ArrowUp size={14} /></IconButton>
                <IconButton label="Move down" disabled={i === ids.length - 1} onClick={() => move(i, 1)}><ArrowDown size={14} /></IconButton>
                {p.managed && <IconButton label="Restart" onClick={() => api.restart(p.id)}><RotateCw size={14} /></IconButton>}
                <IconButton label="Logs" onClick={() => go(`logs/${p.id}`)}><FileText size={14} /></IconButton>
                <IconButton label="Open folder" onClick={() => api.openFolder(p.id)}><FolderOpen size={14} /></IconButton>
                <IconButton label="Edit" onClick={() => go(`edit/${p.id}`)}><Pencil size={13} /></IconButton>
                <IconButton label="Remove from LocalDock" onClick={() => remove(p)}><Trash2 size={14} /></IconButton>
              </div>
              <Switch checked={isOn(p.status) && p.status !== "stopping"} disabled={p.status === "stopping"} pending={["starting", "stopping", "restarting"].includes(p.status)} label={`Toggle ${p.name}`} onChange={(v) => toggle(p, v)} />
            </div>
          ))}
        </div>
      )}
    </Page>
  );
}

function Alert({ children, tone = "bad" }: { children: ReactNode; tone?: "bad" | "warn" | "info" }) {
  return (
    <div className={cx("mb-4 flex gap-2 rounded-md border px-3 py-2 text-[12.5px]",
      tone === "bad" && "border-bad/30 bg-bad/5", tone === "warn" && "border-warn/40 bg-warn/5", tone === "info" && "border-info/30 bg-info/5")}>
      {tone === "info" ? <Info size={15} className="mt-px shrink-0 text-info" /> : <TriangleAlert size={15} className={cx("mt-px shrink-0", tone === "bad" ? "text-bad" : "text-warn")} />}
      <div className="selectable">{children}</div>
    </div>
  );
}

// ---------------- Edit ----------------

function EditView({ snap, id }: { snap: Snapshot; id?: string }) {
  const existing = id ? snap.projects.find((p) => p.id === id) : undefined;
  const [p, setP] = useState<Project>(() => (existing ? { ...existing } : emptyProject()));
  const [args, setArgs] = useState(() => joinArgs(p.args));
  const [envText, setEnvText] = useState(() => Object.entries(p.env).map(([k, v]) => `${k}=${v}`).join("\n"));
  const [err, setErr] = useState("");
  const [saved, setSaved] = useState(false);
  const set = <K extends keyof Project>(k: K, v: Project[K]) => { setP((x) => ({ ...x, [k]: v })); setSaved(false); };

  if (id && !existing) return <Page title="Project not found"><Button onClick={() => go("projects")}>Back</Button></Page>;

  const browse = async (k: "dir" | "cwd" | "runtimePath") => {
    const d = await openDialog({ directory: true, defaultPath: p.dir || undefined });
    if (typeof d === "string") {
      set(k, d);
      if (k === "dir" && !p.name) set("name", d.split(/[\\/]/).pop() ?? "");
    }
  };
  const save = async () => {
    setErr("");
    const env: Record<string, string> = {};
    for (const line of envText.split("\n")) {
      const t = line.trim();
      if (!t || t.startsWith("#")) continue;
      const i = t.indexOf("=");
      if (i <= 0) { setErr(`Environment line isn't KEY=value: ${t}`); return; }
      env[t.slice(0, i).trim()] = t.slice(i + 1);
    }
    try {
      const out = await api.saveProject({ ...p, args: splitArgs(args), env });
      setSaved(true);
      if (!id) go(`edit/${out.id}`);
      else setP(out);
    } catch (e) { setErr(errText(e)); }
  };
  const running = existing && existing.managed;

  return (
    <Page
      title={id ? `Edit ${existing?.name}` : "Add project"}
      subtitle={id ? existing?.dir : "Projects are launched directly, without a shell. Nothing is installed or modified."}
      actions={<>
        <Button onClick={() => go("projects")}>Cancel</Button>
        <Button variant="primary" onClick={save}>{saved ? <><Check size={14} /> Saved</> : "Save"}</Button>
      </>}
    >
      {err && <Alert>{err}</Alert>}
      {running && <Alert tone="info">Changes apply the next time the project starts.</Alert>}
      {p.notes.length > 0 && (
        <Alert tone="warn">
          <div className="mb-1 font-medium">Discovery notes</div>
          <ul className="list-disc pl-4">{p.notes.map((n, i) => <li key={i}>{n}</li>)}</ul>
        </Alert>
      )}
      <div className="grid gap-5">
        <div className="grid grid-cols-2 gap-4">
          <Field label="Name"><Input value={p.name} onChange={(e) => set("name", e.target.value)} placeholder="Inventory API" /></Field>
          <Field label="Framework" hint="Shown as the project icon"><Input value={p.framework} onChange={(e) => set("framework", e.target.value)} placeholder="Express" /></Field>
        </div>
        <Field label="Project folder">
          <div className="flex gap-2">
            <Input value={p.dir} onChange={(e) => set("dir", e.target.value)} placeholder="D:\projects\my-api" className="font-mono text-[12px]" />
            <Button onClick={() => browse("dir")}>Browse</Button>
          </div>
        </Field>
        <div className="grid grid-cols-[1fr_2fr] gap-4">
          <Field label="Command" hint="Program on PATH or a path, e.g. npm, pnpm, python, .\\mvnw.cmd">
            <Input value={p.command} onChange={(e) => set("command", e.target.value)} className="font-mono text-[12px]" />
          </Field>
          <Field label="Arguments" hint='Space separated; use "double quotes" for spaces'>
            <Input value={args} onChange={(e) => { setArgs(e.target.value); setSaved(false); }} className="font-mono text-[12px]" placeholder="run dev" />
          </Field>
        </div>
        <div className="grid grid-cols-3 gap-4">
          <Field label="Port" hint="Injected as PORT; used for status and URLs">
            <Input type="number" min={1} max={65535} value={p.port ?? ""} onChange={(e) => set("port", e.target.value ? Number(e.target.value) : null)} />
          </Field>
          <Field label="Host binding" hint="Injected as HOST when set">
            <select value={p.host} onChange={(e) => set("host", e.target.value)} className="h-8 rounded-md border border-input bg-background px-2 text-[13px]">
              <option value="">Project default</option>
              <option value="0.0.0.0">0.0.0.0 (local network)</option>
              <option value="127.0.0.1">127.0.0.1 (this PC only)</option>
            </select>
          </Field>
          <Field label="Health check" hint="Path like /health, or http:// URL">
            <Input value={p.healthUrl} onChange={(e) => set("healthUrl", e.target.value)} placeholder="/health" className="font-mono text-[12px]" />
          </Field>
        </div>
        <details className="group rounded-lg border border-border">
          <summary className="flex cursor-default list-none items-center gap-2 px-3 py-2.5 font-medium">
            <ChevronDown size={14} className="-rotate-90 transition-transform group-open:rotate-0" /> Advanced
          </summary>
          <div className="grid gap-4 px-3 pb-4">
            <Field label="Working directory" hint="Leave empty to use the project folder">
              <div className="flex gap-2">
                <Input value={p.cwd} onChange={(e) => set("cwd", e.target.value)} className="font-mono text-[12px]" />
                <Button onClick={() => browse("cwd")}>Browse</Button>
              </div>
            </Field>
            <Field label="Runtime path" hint="Folder prepended to PATH, e.g. a specific Node install or a venv's Scripts folder">
              <div className="flex gap-2">
                <Input value={p.runtimePath} onChange={(e) => set("runtimePath", e.target.value)} className="font-mono text-[12px]" />
                <Button onClick={() => browse("runtimePath")}>Browse</Button>
              </div>
            </Field>
            <Field label="Environment file" hint="Optional. Variables are passed to the process and never logged. Most Node projects load .env themselves.">
              <Input value={p.envFile} onChange={(e) => set("envFile", e.target.value)} placeholder=".env.local" className="font-mono text-[12px]" />
            </Field>
            <Field label="Extra environment variables" hint="KEY=value per line. Stored in LocalDock's config file, so keep secrets in an env file instead.">
              <textarea value={envText} onChange={(e) => { setEnvText(e.target.value); setSaved(false); }} rows={3} spellCheck={false}
                className="w-full rounded-md border border-input bg-background px-2.5 py-2 font-mono text-[12px] outline-none focus:border-ring" />
            </Field>
          </div>
        </details>
        <div className="grid gap-1">
          <Checkbox checked={p.autoStart} onChange={(v) => set("autoStart", v)} label="Start when LocalDock starts" />
          <Checkbox checked={p.restartOnCrash} onChange={(v) => set("restartOnCrash", v)} label="Restart automatically if it crashes" hint="Up to 3 times within 5 minutes" />
          <Checkbox checked={p.pinned} onChange={(v) => set("pinned", v)} label="Pin to the top of the tray list" />
        </div>
      </div>
    </Page>
  );
}

// ---------------- Logs ----------------

const ERR_RE = /\b(error|exception|fatal|failed|unhandled|traceback|EADDRINUSE|ECONNREFUSED)\b/i;
const WARN_RE = /\b(warn|warning|deprecated)\b/i;

function LogsView({ snap, id }: { snap: Snapshot; id: string }) {
  const p = snap.projects.find((x) => x.id === id);
  const [lines, setLines] = useState<LogLine[]>([]);
  const [q, setQ] = useState("");
  const [onlyErr, setOnlyErr] = useState(false);
  const [follow, setFollow] = useState(true);
  const box = useRef<HTMLDivElement>(null);

  useEffect(() => {
    api.logs(id).then(setLines);
    const un = listen<{ id: string; line: LogLine }>("log", (e) => {
      if (e.payload.id === id) setLines((l) => { const n = [...l, e.payload.line]; return n.length > 3000 ? n.slice(-3000) : n; });
    });
    return () => { un.then((f) => f()); };
  }, [id]);
  useEffect(() => { if (follow && box.current) box.current.scrollTop = box.current.scrollHeight; }, [lines, follow]);

  const shown = useMemo(() => {
    const ql = q.toLowerCase();
    return lines.filter((l) => (!onlyErr || l.stream === "err" || ERR_RE.test(l.text)) && (!ql || l.text.toLowerCase().includes(ql)));
  }, [lines, q, onlyErr]);

  if (!p) return <Page title="Project not found"><Button onClick={() => go("projects")}>Back</Button></Page>;
  const fmt = (ts: number) => new Date(ts).toLocaleTimeString([], { hour12: false });
  const asText = () => shown.map((l) => `${fmt(l.ts)} ${l.text}`).join("\n");

  return (
    <div className="flex h-full flex-col">
      <div className="flex shrink-0 items-center gap-3 border-b border-border px-5 py-3">
        <FrameworkIcon language={p.language} framework={p.framework} />
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <select value={id} onChange={(e) => go(`logs/${e.target.value}`)} aria-label="Project"
              className="max-w-[260px] truncate rounded-md bg-transparent py-0.5 pr-1 text-[15px] font-semibold outline-none hover:bg-accent">
              {snap.projects.map((x) => <option key={x.id} value={x.id}>{x.name}</option>)}
            </select>
            <StatusLabel status={p.status} className="text-[12px]" />
          </div>
          {p.message && p.status !== "running" && <div className="text-[12px] text-bad">{p.message}</div>}
        </div>
        <div className="flex-1" />
        {p.managed ? (
          <>
            <Button size="sm" onClick={() => api.restart(p.id)}><RotateCw size={13} /> Restart</Button>
            <Button size="sm" onClick={() => api.stop(p.id)}><Square size={12} /> Stop</Button>
          </>
        ) : p.status !== "external" && (
          <Button size="sm" variant="primary" onClick={() => api.start(p.id).catch(() => {})}><Play size={12} /> Start</Button>
        )}
      </div>
      <div className="flex shrink-0 items-center gap-2 px-5 py-2">
        <Input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Filter logs" className="max-w-[260px]" aria-label="Filter logs" />
        <Checkbox checked={onlyErr} onChange={setOnlyErr} label="Errors only" />
        <Checkbox checked={follow} onChange={setFollow} label="Follow" />
        <div className="flex-1" />
        <IconButton label="Copy visible logs" onClick={() => navigator.clipboard.writeText(asText())}><Clipboard size={14} /></IconButton>
        <IconButton label="Export logs" onClick={async () => {
          const path = await saveDialog({ defaultPath: `${p.name.replace(/[^\w-]+/g, "-")}.log`, filters: [{ name: "Log", extensions: ["log", "txt"] }] });
          if (path) await api.exportLogs(p.id, path);
        }}><Download size={14} /></IconButton>
        <IconButton label="Clear logs" onClick={async () => { await api.clearLogs(p.id); setLines([]); }}><Eraser size={14} /></IconButton>
      </div>
      <div
        ref={box}
        onScroll={(e) => { const el = e.currentTarget; const atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 30; if (atBottom !== follow) setFollow(atBottom); }}
        className="selectable mx-5 mb-5 min-h-0 flex-1 overflow-auto rounded-lg border border-border bg-surface px-3 py-2 font-mono text-[12px] leading-[1.55]"
        role="log"
        aria-live="off"
      >
        {shown.length === 0 && <div className="py-6 text-center font-sans text-muted-foreground">{lines.length ? "No lines match." : "No output yet. Start the project to see its logs here."}</div>}
        {shown.map((l, i) => (
          <div key={i} className={cx("flex gap-3 whitespace-pre-wrap break-all",
            l.stream === "sys" ? "text-info" : ERR_RE.test(l.text) ? "text-bad" : WARN_RE.test(l.text) ? "text-warn" : "")}>
            <span className="shrink-0 select-none text-muted-foreground">{fmt(l.ts)}</span>
            <span>{l.text}</span>
          </div>
        ))}
      </div>
    </div>
  );
}

// ---------------- Discover ----------------

function DiscoverView({ snap }: { snap: Snapshot }) {
  const [root, setRoot] = useState(snap.settings.scanRoots[0] ?? "");
  const [reports, setReports] = useState<Report[] | null>(null);
  const [busyScan, setBusy] = useState(false);
  const [sel, setSel] = useState<Set<string>>(new Set());
  const [msg, setMsg] = useState("");
  const [err, setErr] = useState("");

  const key = (c: Candidate) => `${c.project.dir}|${c.project.args.join(" ")}`;
  const registered = (c: Candidate) => snap.projects.some((p) => p.dir.toLowerCase() === c.project.dir.toLowerCase() && p.args.join(" ") === c.project.args.join(" "));
  const accept = (rs: Report[]) => {
    setReports(rs);
    setSel(new Set(rs.flatMap((r) => r.candidates).filter((c) => c.confidence === "verified" && !registered(c)).map(key)));
  };
  const scan = async (dir: string) => {
    setErr(""); setMsg(""); setBusy(true);
    try { accept([await api.discover(dir)]); } catch (e) { setErr(errText(e)); } finally { setBusy(false); }
  };
  const rescan = async () => {
    setErr(""); setMsg(""); setBusy(true);
    try { accept(await api.rescan()); } catch (e) { setErr(errText(e)); } finally { setBusy(false); }
  };
  const all = reports?.flatMap((r) => r.candidates) ?? [];
  const add = async () => {
    const chosen = all.filter((c) => sel.has(key(c))).map((c) => c.project);
    const n = await api.addProjects(chosen);
    setMsg(`Added ${n} project${n === 1 ? "" : "s"}.`);
    setSel(new Set());
  };

  return (
    <Page
      title="Discover projects"
      subtitle="Scans folders for backend projects. Read-only: nothing is executed, installed or modified, and secrets in .env files are never copied."
    >
      <div className="mb-4 flex gap-2">
        <Input value={root} onChange={(e) => setRoot(e.target.value)} placeholder="D:\projects" className="font-mono text-[12px]" aria-label="Folder to scan" />
        <Button onClick={async () => { const d = await openDialog({ directory: true }); if (typeof d === "string") { setRoot(d); scan(d); } }}>Browse</Button>
        <Button variant="primary" disabled={!root || busyScan} onClick={() => scan(root)}>{busyScan ? "Scanning\u2026" : "Scan"}</Button>
        {snap.settings.scanRoots.length > 0 && <Button disabled={busyScan} onClick={rescan}>Rescan saved folders</Button>}
      </div>
      {err && <Alert>{err}</Alert>}
      {msg && <Alert tone="info">{msg} <button className="underline" onClick={() => go("projects")}>View projects</button></Alert>}
      {reports && (
        <>
          <div className="mb-2 flex items-center gap-2 text-muted-foreground">
            <span className="flex-1">{all.length} backend{all.length === 1 ? "" : "s"} found. Verified ones are preselected; review the rest before adding.</span>
            <Button variant="primary" disabled={sel.size === 0} onClick={add}>Add {sel.size || ""} selected</Button>
          </div>
          <div className="mb-6 divide-y divide-border rounded-lg border border-border">
            {all.map((c) => {
              const done = registered(c);
              const k = key(c);
              return (
                <label key={k} className={cx("flex gap-3 px-3 py-2.5", done && "opacity-60")}>
                  <input type="checkbox" disabled={done} checked={sel.has(k)} className="mt-1 h-4 w-4 accent-[var(--switch-on)]"
                    onChange={(e) => setSel((s) => { const n = new Set(s); e.target.checked ? n.add(k) : n.delete(k); return n; })} />
                  <FrameworkIcon language={c.project.language} framework={c.project.framework} />
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="font-medium">{c.project.name}</span>
                      <span className="text-[12px] text-muted-foreground">{c.project.framework}</span>
                      <span className={cx("rounded px-1.5 py-px text-[11px] font-medium", c.confidence === "verified" ? "bg-ok/12 text-ok" : "bg-warn/12 text-warn")}>
                        {c.confidence === "verified" ? "Verified" : "Needs review"}
                      </span>
                      {c.running && <span className="rounded bg-info/12 px-1.5 py-px text-[11px] font-medium text-info">Running now</span>}
                      {done && <span className="text-[11.5px] text-muted-foreground">Already added</span>}
                    </div>
                    <div className="truncate font-mono text-[11.5px] text-muted-foreground">
                      {c.project.command} {c.project.args.join(" ")}{c.project.port ? `  ·  port ${c.project.port}` : ""}  ·  {c.project.dir}
                    </div>
                    {c.project.notes.length > 0 && (
                      <ul className="mt-1 list-disc pl-4 text-[12px] text-muted-foreground">{c.project.notes.map((n, i) => <li key={i}>{n}</li>)}</ul>
                    )}
                  </div>
                </label>
              );
            })}
          </div>
          {reports.some((r) => r.skipped.length) && (
            <details className="text-[12px] text-muted-foreground">
              <summary className="mb-2">Skipped folders ({reports.reduce((n, r) => n + r.skipped.length, 0)})</summary>
              {reports.flatMap((r) => r.skipped).map((s) => <div key={s.dir} className="font-mono">{s.dir} <span className="font-sans">· {s.reason}</span></div>)}
            </details>
          )}
        </>
      )}
    </Page>
  );
}

// ---------------- Settings ----------------

function SettingsView({ snap }: { snap: Snapshot }) {
  const [s, setS] = useState<Settings>(snap.settings);
  const [autostart, setAutostart] = useState<boolean | null>(null);
  const [err, setErr] = useState("");
  useEffect(() => {
    autostartEnabled().then(setAutostart).catch(() => setAutostart(false));
    const un = listen("autostart-changed", () => autostartEnabled().then(setAutostart));
    return () => { un.then((f) => f()); };
  }, []);
  const update = async (next: Settings) => {
    setS(next);
    try { await api.saveSettings(next); setErr(""); } catch (e) { setErr(errText(e)); }
  };
  const row = "flex items-center gap-4 px-4 py-3";

  return (
    <Page title="Settings">
      {err && <Alert>{err}</Alert>}
      <Section title="General">
        <div className="divide-y divide-border">
          <div className={row}>
            <div className="flex-1">
              <div>Start with Windows</div>
              <div className="text-[12px] text-muted-foreground">Launch LocalDock in the tray when you sign in</div>
            </div>
            <Switch label="Start with Windows" checked={!!autostart} disabled={autostart === null}
              onChange={async (v) => { try { await (v ? enableAutostart() : disableAutostart()); } catch (e) { setErr(errText(e)); } setAutostart(await autostartEnabled()); }} />
          </div>
          <div className={row}>
            <div className="flex-1">
              <div>Stop projects when LocalDock quits</div>
              <div className="text-[12px] text-muted-foreground">When off, running projects keep running and show as External next time</div>
            </div>
            <Switch label="Stop projects on quit" checked={s.stopOnExit} onChange={(v) => update({ ...s, stopOnExit: v })} />
          </div>
          <div className={row}>
            <div className="flex-1">
              <div>Startup timeout</div>
              <div className="text-[12px] text-muted-foreground">How long to wait for a project's port to open</div>
            </div>
            <select value={s.startTimeoutSecs} onChange={(e) => update({ ...s, startTimeoutSecs: Number(e.target.value) })}
              className="h-8 rounded-md border border-input bg-background px-2">
              {[30, 60, 90, 180, 300].map((n) => <option key={n} value={n}>{n} seconds</option>)}
            </select>
          </div>
        </div>
      </Section>

      <Section title="Network">
        <div className="divide-y divide-border">
          <div className={row}>
            <div className="flex-1">
              <div>Interface for network URLs</div>
              <div className="text-[12px] text-muted-foreground">Automatic uses the adapter with the default route</div>
            </div>
            <select value={s.preferredInterface} onChange={(e) => update({ ...s, preferredInterface: e.target.value })}
              className="h-8 max-w-[300px] rounded-md border border-input bg-background px-2">
              <option value="">Automatic{snap.network.ip ? ` (${snap.network.ip})` : ""}</option>
              {snap.network.interfaces.map((i) => <option key={i.name + i.ip} value={i.name}>{i.name}: {i.ip}</option>)}
            </select>
          </div>
          <div className="px-4 py-3 text-[12.5px]">
            <div className="mb-1.5 font-medium">If other devices can't reach a project</div>
            <ol className="list-decimal space-y-1 pl-4 text-muted-foreground">
              <li>The project must listen on all interfaces (0.0.0.0 or ::). LocalDock warns when it is bound to 127.0.0.1.</li>
              <li>Windows Firewall must allow the runtime (e.g. node.exe) on <b>Private</b> networks. Accept the prompt Windows shows on first launch, or add a rule in Windows Security. LocalDock never changes firewall rules.</li>
              <li>Your Wi-Fi network profile should be <b>Private</b> (Settings → Network &amp; internet → your network).</li>
              <li>Both devices must be on the same network. Guest networks and "AP/client isolation" on routers block device-to-device traffic.</li>
              <li>VPNs can change routing. Pick the right adapter above if the IP looks wrong.</li>
            </ol>
          </div>
        </div>
      </Section>

      <Section title="Scan folders">
        {s.scanRoots.length === 0 ? (
          <div className="px-4 py-3 text-muted-foreground">No folders yet. Use Discover to add one.</div>
        ) : (
          <div className="divide-y divide-border">
            {s.scanRoots.map((r) => (
              <div key={r} className="flex items-center gap-2 px-4 py-2">
                <span className="flex-1 font-mono text-[12px]">{r}</span>
                <IconButton label="Remove folder" onClick={() => update({ ...s, scanRoots: s.scanRoots.filter((x) => x !== r) })}><Trash2 size={14} /></IconButton>
              </div>
            ))}
          </div>
        )}
      </Section>

      <div className="flex items-center gap-3 text-[12px] text-muted-foreground">
        <span className="flex-1">LocalDock 1.0.0</span>
        <Button variant="danger" size="sm" onClick={() => api.quit()}>Quit LocalDock</Button>
      </div>
    </Page>
  );
}
