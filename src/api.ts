import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";

export type Status =
  | "stopped" | "starting" | "running" | "stopping" | "restarting"
  | "error" | "portConflict" | "configRequired" | "external";

export interface Project {
  id: string;
  name: string;
  dir: string;
  cwd: string;
  command: string;
  args: string[];
  port: number | null;
  host: string;
  envFile: string;
  env: Record<string, string>;
  runtimePath: string;
  healthUrl: string;
  autoStart: boolean;
  restartOnCrash: boolean;
  pinned: boolean;
  language: string;
  framework: string;
  notes: string[];
}

export interface View extends Project {
  status: Status;
  message: string;
  pid: number | null;
  startedAt: number | null;
  managed: boolean;
  listening: boolean;
  bind: "all" | "localhost" | "specific" | "none";
  listenerPid: number | null;
  externalName: string | null;
  localUrl: string | null;
  lanUrl: string | null;
}

export interface Iface { name: string; ip: string; kind: "wifi" | "ethernet" | "other" }
export interface Settings { stopOnExit: boolean; scanRoots: string[]; startTimeoutSecs: number; preferredInterface: string }
export interface Snapshot {
  projects: View[];
  network: { ip: string | null; interface: Iface | null; interfaces: Iface[] };
  running: number;
  configError: string | null;
  settings: Settings;
}
export interface LogLine { ts: number; stream: "out" | "err" | "sys"; text: string }
export interface Candidate { project: Project; confidence: "verified" | "review"; running: boolean }
export interface Report { root: string; candidates: Candidate[]; skipped: { dir: string; reason: string }[] }

export const api = {
  state: () => invoke<Snapshot>("get_state"),
  refresh: () => invoke<Snapshot>("refresh"),
  start: (id: string) => invoke<void>("start_project", { id }),
  stop: (id: string) => invoke<void>("stop_project", { id }),
  restart: (id: string) => invoke<void>("restart_project", { id }),
  stopExternal: (id: string, pid: number) => invoke<void>("stop_external", { id, pid }),
  startAll: () => invoke<string[]>("start_all"),
  stopAll: () => invoke<void>("stop_all"),
  saveProject: (project: Project) => invoke<Project>("save_project", { project }),
  addProjects: (projects: Project[]) => invoke<number>("add_projects", { projects }),
  remove: (id: string) => invoke<void>("remove_project", { id }),
  reorder: (ids: string[]) => invoke<void>("reorder", { ids }),
  setPinned: (id: string, pinned: boolean) => invoke<void>("set_pinned", { id, pinned }),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),
  dismissConfigError: () => invoke<void>("dismiss_config_error"),
  logs: (id: string) => invoke<LogLine[]>("get_logs", { id }),
  clearLogs: (id: string) => invoke<void>("clear_logs", { id }),
  exportLogs: (id: string, path: string) => invoke<void>("export_logs", { id, path }),
  discover: (root: string) => invoke<Report>("discover", { root }),
  rescan: () => invoke<Report[]>("rescan"),
  openUrl: (url: string) => invoke<void>("open_url", { url }),
  openFolder: (id: string) => invoke<void>("open_folder", { id }),
  openManager: (view: string) => invoke<void>("open_manager", { view }),
  hidePopup: () => invoke<void>("hide_popup"),
  quit: () => invoke<void>("quit"),
};

export function useSnapshot(): Snapshot | null {
  const [snap, setSnap] = useState<Snapshot | null>(null);
  useEffect(() => {
    let alive = true;
    api.state().then((s) => alive && setSnap(s));
    const un = listen<Snapshot>("state", (e) => setSnap(e.payload));
    return () => { alive = false; un.then((f) => f()); };
  }, []);
  return snap;
}

/** Re-renders every second while mounted (for uptime). */
export function useNow(active = true) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    if (!active) return;
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, [active]);
  return now;
}

export const isOn = (s: Status) => s === "running" || s === "starting" || s === "restarting" || s === "external" || s === "stopping";
export const busy = (s: Status) => s === "starting" || s === "stopping" || s === "restarting";

export function uptime(startedAt: number | null, now: number) {
  if (!startedAt) return "";
  const s = Math.max(0, Math.floor((now - startedAt) / 1000));
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m}m`;
  const h = Math.floor(m / 60);
  return h < 24 ? `${h}h ${m % 60}m` : `${Math.floor(h / 24)}d ${h % 24}h`;
}

export const STATUS_LABEL: Record<Status, string> = {
  stopped: "Stopped",
  starting: "Starting",
  running: "Running",
  stopping: "Stopping",
  restarting: "Restarting",
  error: "Error",
  portConflict: "Port in use",
  configRequired: "Setup needed",
  external: "External",
};

export function errText(e: unknown) {
  return typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e);
}

/** Splits an argument string, honouring double quotes: `run "my script"` -> ["run", "my script"]. */
export function splitArgs(s: string): string[] {
  const out: string[] = [];
  let cur = "", q = false, has = false;
  for (const ch of s) {
    if (ch === '"') { q = !q; has = true; }
    else if (/\s/.test(ch) && !q) { if (has || cur) out.push(cur); cur = ""; has = false; }
    else { cur += ch; has = true; }
  }
  if (has || cur) out.push(cur);
  return out;
}
export const joinArgs = (a: string[]) => a.map((x) => (/\s/.test(x) || x === "" ? `"${x}"` : x)).join(" ");

export const emptyProject = (): Project => ({
  id: "", name: "", dir: "", cwd: "", command: "npm", args: ["run", "dev"], port: null, host: "", envFile: "",
  env: {}, runtimePath: "", healthUrl: "", autoStart: false, restartOnCrash: false, pinned: false,
  language: "", framework: "", notes: [],
});
