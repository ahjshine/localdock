import { listen } from "@tauri-apps/api/event";
import { ask } from "@tauri-apps/plugin-dialog";
import {
  ChevronRight, ExternalLink, FileText, FolderOpen, Globe, Monitor, Pencil, Pin, Play, Plus, RefreshCw, RotateCw,
  ScanSearch, Search, Settings, Square, TriangleAlert, Wifi, WifiOff, Cable,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { api, busy, errText, isOn, uptime, useNow, useSnapshot, type View } from "./api";
import { Button, CopyButton, FrameworkIcon, IconButton, StatusLabel, Switch, cx } from "./ui";

export default function Popup() {
  const snap = useSnapshot();
  const [query, setQuery] = useState("");
  const [open, setOpen] = useState<string | null>(null);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [toast, setToast] = useState<string | null>(null);
  const [visible, setVisible] = useState(true);
  const now = useNow(visible);
  const searchRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") { if (query) setQuery(""); else api.hidePopup(); }
      if (e.key === "f" && e.ctrlKey) { e.preventDefault(); searchRef.current?.focus(); }
    };
    const onVis = () => setVisible(document.visibilityState === "visible");
    window.addEventListener("keydown", onKey);
    document.addEventListener("visibilitychange", onVis);
    const un = listen("popup-shown", () => { setVisible(true); api.refresh(); });
    return () => { window.removeEventListener("keydown", onKey); document.removeEventListener("visibilitychange", onVis); un.then((f) => f()); };
  }, [query]);

  const projects = useMemo(() => {
    const list = snap?.projects ?? [];
    const q = query.trim().toLowerCase();
    const filtered = q
      ? list.filter((p) => [p.name, p.framework, String(p.port ?? ""), p.dir].some((s) => s.toLowerCase().includes(q)))
      : list;
    return [...filtered].sort((a, b) => Number(b.pinned) - Number(a.pinned));
  }, [snap, query]);

  if (!snap) return <div className="h-full bg-background" />;

  const flash = (m: string) => { setToast(m); setTimeout(() => setToast(null), 3500); };
  const run = async (id: string, f: () => Promise<unknown>) => {
    setErrors((e) => ({ ...e, [id]: "" }));
    try { await f(); } catch (e) { setErrors((x) => ({ ...x, [id]: errText(e) })); setOpen(id); }
  };

  const toggle = async (p: View, on: boolean) => {
    if (p.status === "external") {
      const ok = await ask(
        `${p.name} is running outside LocalDock (${p.externalName ?? "unknown"}, PID ${p.listenerPid}).\n\nStop that process and its child processes?`,
        { title: "Stop external process?", kind: "warning", okLabel: "Stop process", cancelLabel: "Cancel" },
      );
      if (ok && p.listenerPid) run(p.id, () => api.stopExternal(p.id, p.listenerPid!));
      return;
    }
    run(p.id, () => (on ? api.start(p.id) : api.stop(p.id)));
  };

  const managedRunning = snap.projects.filter((p) => p.managed).length;
  const net = snap.network;
  const NetIcon = !net.ip ? WifiOff : net.interface?.kind === "ethernet" ? Cable : Wifi;

  return (
    <div className="flex h-full flex-col overflow-hidden border border-border bg-background">
      {/* Header */}
      <header className="flex h-12 shrink-0 items-center gap-2.5 px-3.5" data-tauri-drag-region>
        <img src="/icon.png" alt="" className="h-6 w-6" data-tauri-drag-region />
        <div className="min-w-0 flex-1" data-tauri-drag-region>
          <div className="text-[13px] font-semibold leading-tight" data-tauri-drag-region>LocalDock</div>
          <div className="text-[11.5px] text-muted-foreground leading-tight" data-tauri-drag-region>
            {snap.running === 0 ? "Nothing running" : `${snap.running} of ${snap.projects.length} running`}
          </div>
        </div>
        <IconButton label="Refresh status" onClick={() => api.refresh()}><RefreshCw size={15} /></IconButton>
        <IconButton label="Settings" onClick={() => api.openManager("settings")}><Settings size={15} /></IconButton>
      </header>

      {/* Network */}
      <div className="mx-3 mb-2 flex h-10 shrink-0 items-center gap-2.5 rounded-lg bg-surface px-3">
        <NetIcon size={15} className={net.ip ? "text-foreground" : "text-muted-foreground"} aria-hidden />
        <div className="min-w-0 flex-1">
          {net.ip ? (
            <div className="flex items-baseline gap-2">
              <span className="selectable font-mono text-[12.5px] font-medium">{net.ip}</span>
              <span className="truncate text-[11.5px] text-muted-foreground">{net.interface?.name}</span>
            </div>
          ) : (
            <span className="text-muted-foreground">Not connected to a network</span>
          )}
        </div>
        {net.ip && <CopyButton text={net.ip} label="Copy IP address" />}
      </div>

      {snap.configError && (
        <div className="mx-3 mb-2 flex items-start gap-2 rounded-lg border border-warn/40 px-3 py-2 text-[12px]">
          <TriangleAlert size={14} className="mt-0.5 shrink-0 text-warn" />
          <span className="flex-1">{snap.configError}</span>
          <button className="text-muted-foreground hover:text-foreground" onClick={() => api.dismissConfigError()}>Dismiss</button>
        </div>
      )}

      {snap.projects.length > 4 && (
        <div className="relative mx-3 mb-1.5 shrink-0">
          <Search size={14} className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-muted-foreground" />
          <input
            ref={searchRef}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search projects"
            aria-label="Search projects"
            className="h-8 w-full rounded-md border border-transparent bg-surface pl-8 pr-2 text-[13px] outline-none placeholder:text-muted-foreground focus:border-ring"
          />
        </div>
      )}

      {/* Project list */}
      <div className="min-h-0 flex-1 overflow-y-auto px-1.5 pb-1.5" role="list">
        {snap.projects.length === 0 ? (
          <Empty />
        ) : projects.length === 0 ? (
          <p className="px-3 py-8 text-center text-muted-foreground">No projects match &ldquo;{query}&rdquo;</p>
        ) : (
          projects.map((p) => (
            <Row
              key={p.id}
              p={p}
              now={now}
              open={open === p.id}
              error={errors[p.id]}
              onOpen={() => setOpen(open === p.id ? null : p.id)}
              onToggle={(v) => toggle(p, v)}
              onRestart={() => run(p.id, () => api.restart(p.id))}
            />
          ))
        )}
      </div>

      {toast && <div className="mx-3 mb-2 rounded-md bg-surface px-3 py-2 text-[12px]">{toast}</div>}

      {/* Footer */}
      <footer className="flex h-12 shrink-0 items-center gap-1 border-t border-border px-2">
        <IconButton label="Add project" onClick={() => api.openManager("new")}><Plus size={16} /></IconButton>
        <IconButton label="Discover projects" onClick={() => api.openManager("discover")}><ScanSearch size={15} /></IconButton>
        <IconButton label="Manage projects" onClick={() => api.openManager("projects")}><Pencil size={14} /></IconButton>
        <div className="flex-1" />
        <Button
          size="sm"
          variant="ghost"
          disabled={managedRunning === 0}
          onClick={() => api.stopAll()}
        >
          <Square size={12} /> Stop all
        </Button>
        <Button
          size="sm"
          disabled={snap.projects.every((p) => isOn(p.status))}
          onClick={async () => {
            const errs = await api.startAll();
            if (errs.length) flash(`${errs.length} project${errs.length > 1 ? "s" : ""} couldn’t start. Expand them for details.`);
          }}
        >
          <Play size={12} /> Start all
        </Button>
      </footer>
    </div>
  );
}

function Empty() {
  return (
    <div className="grid place-items-center gap-3 px-6 py-12 text-center">
      <ScanSearch size={28} className="text-muted-foreground" />
      <div>
        <div className="font-medium">No projects yet</div>
        <div className="text-muted-foreground">Scan a folder to find your backends, or add one by hand.</div>
      </div>
      <div className="flex gap-2">
        <Button size="sm" variant="primary" onClick={() => api.openManager("discover")}>Scan a folder</Button>
        <Button size="sm" onClick={() => api.openManager("new")}>Add manually</Button>
      </div>
    </div>
  );
}

function Row({ p, now, open, error, onOpen, onToggle, onRestart }: {
  p: View; now: number; open: boolean; error?: string;
  onOpen: () => void; onToggle: (v: boolean) => void; onRestart: () => void;
}) {
  const on = isOn(p.status);
  const sub: string[] = [];
  if (p.port) sub.push(`:${p.port}`);
  if (p.status === "running" && p.startedAt) sub.push(uptime(p.startedAt, now));
  const problem = error || (["error", "portConflict", "configRequired"].includes(p.status) ? p.message : "");

  return (
    <div role="listitem" className={cx("rounded-lg transition-colors", open ? "bg-surface" : "hover:bg-accent/60")}>
      <div className="flex h-[52px] items-center gap-2.5 pl-2 pr-2.5">
        <button
          onClick={onOpen}
          aria-expanded={open}
          aria-label={`${p.name} details`}
          className="flex min-w-0 flex-1 items-center gap-2.5 rounded-md text-left"
        >
          <FrameworkIcon language={p.language} framework={p.framework} />
          <span className="min-w-0 flex-1">
            <span className="flex items-center gap-1">
              <span className="truncate font-medium">{p.name}</span>
              {p.pinned && <Pin size={11} className="shrink-0 text-muted-foreground" aria-label="Pinned" />}
            </span>
            <span className="flex items-center gap-2 text-[11.5px]">
              <StatusLabel status={p.status} />
              <span className="truncate text-muted-foreground">{sub.join(" · ")}</span>
            </span>
          </span>
          <ChevronRight size={14} className={cx("shrink-0 text-muted-foreground transition-transform", open && "rotate-90")} aria-hidden />
        </button>
        <Switch
          checked={on && p.status !== "stopping"}
          pending={busy(p.status)}
          disabled={p.status === "stopping"}
          onChange={onToggle}
          label={`${on ? "Stop" : "Start"} ${p.name}`}
        />
      </div>

      {open && (
        <div className="grid gap-2 px-3 pb-3 pt-0.5 text-[12px]">
          {problem && (
            <div className="flex gap-2 rounded-md border border-bad/30 bg-bad/5 px-2.5 py-2">
              <TriangleAlert size={14} className="mt-px shrink-0 text-bad" aria-hidden />
              <span className="selectable">{problem}</span>
            </div>
          )}
          {p.status === "external" && (
            <div className="rounded-md bg-info/8 px-2.5 py-2 text-[12px]">
              {p.message}. Turn the switch off to stop it (LocalDock asks first).
            </div>
          )}
          {p.localUrl && <UrlRow icon={<Monitor size={13} />} label="Local" url={p.localUrl} />}
          {p.lanUrl && <UrlRow icon={<Globe size={13} />} label="Network" url={p.lanUrl} dim={p.listening && p.bind === "localhost"} />}
          {p.listening && p.bind === "localhost" && (
            <p className="text-[11.5px] text-warn">
              Bound to 127.0.0.1, so other devices can't reach it. Set the host to 0.0.0.0 in the project settings if the project reads HOST.
            </p>
          )}
          {on && !p.listening && p.status === "running" && p.port && (
            <p className="text-[11.5px] text-muted-foreground">Process is running, but nothing is listening on port {p.port} right now.</p>
          )}
          <div className="flex items-center gap-3 text-[11.5px] text-muted-foreground">
            {(p.pid || p.listenerPid) && <span>PID {p.managed ? p.pid : p.listenerPid}</span>}
            {p.status === "running" && p.startedAt && <span>Up {uptime(p.startedAt, now)}</span>}
            <span className="truncate">{p.framework || p.language}</span>
          </div>
          <div className="-ml-1 flex items-center gap-0.5">
            {p.managed && <IconButton label="Restart" onClick={onRestart}><RotateCw size={14} /></IconButton>}
            <IconButton label="View logs" onClick={() => api.openManager(`logs/${p.id}`)}><FileText size={14} /></IconButton>
            <IconButton label="Open folder" onClick={() => api.openFolder(p.id)}><FolderOpen size={14} /></IconButton>
            <IconButton label="Edit configuration" onClick={() => api.openManager(`edit/${p.id}`)}><Pencil size={13} /></IconButton>
            <IconButton label={p.pinned ? "Unpin" : "Pin to top"} onClick={() => api.setPinned(p.id, !p.pinned)}>
              <Pin size={13} className={p.pinned ? "fill-current" : ""} />
            </IconButton>
          </div>
        </div>
      )}
    </div>
  );
}

function UrlRow({ icon, label, url, dim }: { icon: React.ReactNode; label: string; url: string; dim?: boolean }) {
  return (
    <div className={cx("flex h-7 items-center gap-2 rounded-md bg-background pl-2 pr-0.5", dim && "opacity-60")}>
      <span className="text-muted-foreground" aria-hidden>{icon}</span>
      <span className="w-14 shrink-0 text-muted-foreground">{label}</span>
      <span className="selectable min-w-0 flex-1 truncate font-mono text-[11.5px]">{url}</span>
      <CopyButton text={url} label={`Copy ${label.toLowerCase()} URL`} />
      <IconButton label={`Open ${label.toLowerCase()} URL`} onClick={() => api.openUrl(url)}><ExternalLink size={13} /></IconButton>
    </div>
  );
}
