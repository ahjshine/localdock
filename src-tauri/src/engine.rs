//! Process lifecycle + monitoring. One `Engine` owns the registry, runtime state and the monitor thread.
use crate::config::{now_ms, parse_env_file, Config, Project, Store};
use crate::logs::{self, LogLine};
use crate::net::{self, NetInfo};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tauri::{AppHandle, Emitter};

#[cfg(windows)]
use crate::winproc::{self, Job};
#[cfg(windows)]
use std::os::windows::{io::AsRawHandle, process::CommandExt};

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    #[default]
    Stopped,
    Starting,
    Running,
    Stopping,
    Restarting,
    Error,
    PortConflict,
    ConfigRequired,
    External,
}

#[derive(Default)]
struct Rt {
    status: Status,
    message: String,
    pid: Option<u32>,
    started_at: Option<u64>,
    #[cfg(windows)]
    job: Option<Arc<Job>>,
    /// Bumped on every spawn so late events from an old process are ignored.
    gen: u64,
    listening: bool,
    bind: &'static str,
    listener_pid: Option<u32>,
    external_name: Option<String>,
    crashes: Vec<u64>,
    logs: VecDeque<LogLine>,
    recent_err: VecDeque<String>,
}

impl Rt {
    fn managed(&self) -> bool {
        #[cfg(windows)]
        { self.job.is_some() }
        #[cfg(not(windows))]
        { false }
    }
    fn push(&mut self, stream: &'static str, text: String) -> LogLine {
        if stream == "err" {
            self.recent_err.push_back(text.clone());
            if self.recent_err.len() > 12 { self.recent_err.pop_front(); }
        }
        let l = LogLine { ts: now_ms(), stream, text };
        self.logs.push_back(l.clone());
        if self.logs.len() > logs::MAX_LINES { self.logs.pop_front(); }
        l
    }
}

#[derive(Serialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct View {
    #[serde(flatten)]
    pub project: Project,
    pub status: Status,
    pub message: String,
    pub pid: Option<u32>,
    pub started_at: Option<u64>,
    pub managed: bool,
    pub listening: bool,
    /// "all" | "localhost" | "specific" | "none"
    pub bind: &'static str,
    pub listener_pid: Option<u32>,
    pub external_name: Option<String>,
    pub local_url: Option<String>,
    pub lan_url: Option<String>,
}

#[derive(Serialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub projects: Vec<View>,
    pub network: NetInfo,
    pub running: usize,
    pub config_error: Option<String>,
    pub settings: crate::config::Settings,
}

#[derive(Serialize, Clone)]
struct LogEvent<'a> {
    id: &'a str,
    line: &'a LogLine,
}

pub struct Engine {
    pub store: Store,
    pub cfg: Mutex<Config>,
    rts: Mutex<HashMap<String, Rt>>,
    net: Mutex<NetInfo>,
    pub config_error: Mutex<Option<String>>,
    app: AppHandle,
    wake_tx: Mutex<Sender<()>>,
    last: Mutex<Option<Snapshot>>,
    on_running: Box<dyn Fn(usize) + Send + Sync>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

impl Engine {
    pub fn new(app: AppHandle, store: Store, on_running: Box<dyn Fn(usize) + Send + Sync>) -> (Arc<Engine>, Receiver<()>) {
        let (cfg, err) = store.load();
        let (tx, rx) = channel();
        let e = Arc::new(Engine {
            store,
            cfg: Mutex::new(cfg),
            rts: Mutex::new(HashMap::new()),
            net: Mutex::new(NetInfo::default()),
            config_error: Mutex::new(err),
            app,
            wake_tx: Mutex::new(tx),
            last: Mutex::new(None),
            on_running,
        });
        (e, rx)
    }

    pub fn wake(&self) { let _ = lock(&self.wake_tx).send(()); }

    pub fn project(&self, id: &str) -> Result<Project, String> {
        lock(&self.cfg).projects.iter().find(|p| p.id == id).cloned().ok_or_else(|| "Project not found".to_string())
    }

    pub fn save_config(&self) -> Result<(), String> {
        let c = lock(&self.cfg).clone();
        self.store.save(&c)
    }

    // ---------- lifecycle ----------

    pub fn start(self: &Arc<Self>, id: &str) -> Result<(), String> {
        let p = self.project(id)?;
        let mut rts = lock(&self.rts);
        let rt = rts.entry(id.to_string()).or_default();
        if rt.managed() { return Ok(()); } // already running under LocalDock: never launch twice
        let res = self.spawn(&p, rt);
        if let Err(msg) = &res {
            let l = rt.push("sys", msg.clone());
            self.emit_log(id, &l);
        }
        drop(rts);
        self.wake();
        res
    }

    fn preflight(&self, p: &Project, rt: &mut Rt) -> Result<(PathBuf, Vec<(String, String)>, PathBuf), String> {
        let wd = p.work_dir();
        let fail = |rt: &mut Rt, status: Status, msg: String| { rt.status = status; rt.message = msg.clone(); Err(msg) };
        if !wd.is_dir() {
            return fail(rt, Status::ConfigRequired, format!("Working directory not found: {}", wd.display()));
        }
        let mut env: Vec<(String, String)> = vec![];
        if let Some(f) = p.env_file_path() {
            match std::fs::read_to_string(&f) {
                Ok(t) => env.extend(parse_env_file(&t)),
                Err(_) => return fail(rt, Status::ConfigRequired, format!("Environment file not found: {}", f.display())),
            }
        }
        env.extend(p.env.iter().map(|(k, v)| (k.clone(), v.clone())));
        if let Some(port) = p.port { env.push(("PORT".into(), port.to_string())); }
        if !p.host.trim().is_empty() { env.push(("HOST".into(), p.host.trim().to_string())); }
        let mut path = std::env::var("PATH").unwrap_or_default();
        if !p.runtime_path.trim().is_empty() {
            path = format!("{};{}", p.runtime_path.trim(), path);
            env.push(("PATH".into(), path.clone()));
        }
        let Some(program) = resolve_program(&p.command, &wd, &path) else {
            return fail(rt, Status::ConfigRequired, format!("\u{201c}{}\u{201d} was not found. Install it or set the runtime path in the project settings.", p.command));
        };
        let node_cmd = ["npm", "pnpm", "yarn", "npx", "node", "nodemon", "tsx", "bun"].contains(&p.command.to_ascii_lowercase().trim_end_matches(".cmd").trim_end_matches(".exe"));
        if node_cmd && wd.join("package.json").is_file() && !has_node_modules(&wd) {
            return fail(rt, Status::ConfigRequired, format!(
                "Dependencies aren't installed (no node_modules). Run \u{201c}{} install\u{201d} in {} first. LocalDock never installs packages for you.",
                if p.command.starts_with("pnpm") { "pnpm" } else if p.command.starts_with("yarn") { "yarn" } else { "npm" }, wd.display()));
        }
        if let Some(port) = p.port {
            let owners: Vec<u32> = net::listeners().into_iter().filter(|l| l.port == port).map(|l| l.pid).collect();
            if let Some(pid) = owners.first() {
                let name = net::process_name(*pid).unwrap_or_else(|| "another process".into());
                return fail(rt, Status::PortConflict, format!("Port {port} is already used by {name} (PID {pid}). Stop it or change this project's port."));
            }
        }
        Ok((wd, env, program))
    }

    #[cfg(windows)]
    fn spawn(self: &Arc<Self>, p: &Project, rt: &mut Rt) -> Result<(), String> {
        let (wd, env, program) = self.preflight(p, rt)?;
        let kill_on_close = lock(&self.cfg).settings.stop_on_exit;
        let mut cmd = Command::new(&program);
        cmd.args(&p.args)
            .current_dir(&wd)
            .envs(env)
            .env("FORCE_COLOR", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(winproc::CREATE_NO_WINDOW | winproc::CREATE_NEW_PROCESS_GROUP);
        let job = Job::new(kill_on_close).map_err(|e| format!("Could not create job object: {e}"))?;
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                rt.status = Status::Error;
                rt.message = format!("Failed to launch {}: {e}", p.command);
                return Err(rt.message.clone());
            }
        };
        // shortcut: assigned right after spawn; a grandchild forked within microseconds could escape the job.
        // Upgrade path: CREATE_SUSPENDED + ResumeThread if that ever shows up in practice.
        job.assign(child.as_raw_handle() as _);
        rt.gen += 1;
        let gen = rt.gen;
        rt.job = Some(Arc::new(job));
        rt.pid = Some(child.id());
        rt.started_at = Some(now_ms());
        rt.status = Status::Starting;
        rt.message.clear();
        rt.recent_err.clear();
        let line = format!("$ {} {}   (in {})", p.command, p.args.join(" "), wd.display());
        let l = rt.push("sys", line);
        self.emit_log(&p.id, &l);

        if let Some(out) = child.stdout.take() { self.reader(p.id.clone(), out, "out"); }
        if let Some(err) = child.stderr.take() { self.reader(p.id.clone(), err, "err"); }
        let me = self.clone();
        let id = p.id.clone();
        std::thread::spawn(move || {
            let code = child.wait().ok().and_then(|s| s.code());
            me.on_exit(&id, gen, code);
        });
        Ok(())
    }

    #[cfg(not(windows))]
    fn spawn(self: &Arc<Self>, _p: &Project, _rt: &mut Rt) -> Result<(), String> { Err("LocalDock supports Windows only".into()) }

    fn reader(self: &Arc<Self>, id: String, src: impl Read + Send + 'static, stream: &'static str) {
        let me = self.clone();
        std::thread::spawn(move || {
            let mut r = BufReader::new(src);
            let mut buf = Vec::with_capacity(256);
            loop {
                buf.clear();
                match r.read_until(b'\n', &mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let text = logs::redact(&logs::strip_ansi(&String::from_utf8_lossy(&buf)));
                        if text.trim().is_empty() { continue; }
                        let line = {
                            let mut rts = lock(&me.rts);
                            let Some(rt) = rts.get_mut(&id) else { continue };
                            rt.push(stream, text)
                        };
                        me.emit_log(&id, &line);
                    }
                }
            }
        });
    }

    fn emit_log(&self, id: &str, line: &LogLine) {
        let _ = self.app.emit_to("manager", "log", LogEvent { id, line });
    }

    #[cfg(windows)]
    fn on_exit(self: &Arc<Self>, id: &str, gen: u64, code: Option<i32>) {
        let p = self.project(id).ok();
        let mut restart_after: Option<u64> = None;
        {
            let mut rts = lock(&self.rts);
            let Some(rt) = rts.get_mut(id) else { return };
            if rt.gen != gen { return; }
            let stopping = matches!(rt.status, Status::Stopping | Status::Restarting);
            if !stopping {
                // Unexpected exit: clean up any orphaned grandchildren.
                if let Some(j) = rt.job.take() { j.terminate(); }
            } else if let Some(j) = &rt.job {
                if j.active() == 0 { rt.job = None; }
            }
            if rt.job.is_none() {
                rt.pid = None;
                rt.started_at = None;
            }
            let code_s = code.map(|c| c.to_string()).unwrap_or_else(|| "unknown".into());
            match rt.status {
                Status::Stopping => {}
                Status::Restarting => {}
                _ => {
                    let recent: Vec<String> = rt.recent_err.iter().cloned().collect();
                    let why = logs::explain(&recent).or_else(|| {
                        let tail: Vec<String> = rt.logs.iter().rev().take(15).map(|l| l.text.clone()).collect();
                        logs::explain(&tail)
                    });
                    rt.status = Status::Error;
                    rt.message = match why {
                        Some(w) => format!("{w} (exit code {code_s})"),
                        None => format!("The process exited unexpectedly with code {code_s}. Open the logs for details."),
                    };
                    let now = now_ms();
                    rt.crashes.retain(|t| now - *t < 5 * 60_000);
                    rt.crashes.push(now);
                    if p.as_ref().map(|p| p.restart_on_crash).unwrap_or(false) && rt.crashes.len() <= 3 {
                        rt.status = Status::Restarting;
                        rt.message = format!("Crashed (code {code_s}). Restarting, attempt {} of 3\u{2026}", rt.crashes.len());
                        restart_after = Some(2000);
                    }
                }
            }
            let msg = format!("Process exited with code {code_s}");
            let l = rt.push("sys", msg);
            self.emit_log(id, &l);
        }
        if let Some(ms) = restart_after {
            let me = self.clone();
            let id = id.to_string();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(ms));
                let still = lock(&me.rts).get(&id).map(|r| r.status == Status::Restarting).unwrap_or(false);
                if still { let _ = me.start(&id); }
            });
        }
        self.wake();
    }

    /// Graceful stop (Ctrl+Break to the process group), then terminate the whole job after a grace period.
    #[cfg(windows)]
    pub fn stop(self: &Arc<Self>, id: &str, then_restart: bool) -> Result<(), String> {
        let (job, pid, gen) = {
            let mut rts = lock(&self.rts);
            let rt = rts.entry(id.to_string()).or_default();
            let Some(job) = rt.job.clone() else {
                if rt.status == Status::External {
                    return Err("This service was started outside LocalDock. Confirm to stop it.".into());
                }
                if !matches!(rt.status, Status::Starting | Status::Running) {
                    rt.status = Status::Stopped;
                    rt.message.clear();
                }
                drop(rts);
                if then_restart { return self.start(id); }
                self.wake();
                return Ok(());
            };
            rt.status = if then_restart { Status::Restarting } else { Status::Stopping };
            rt.message.clear();
            (job, rt.pid, rt.gen)
        };
        self.wake();
        let me = self.clone();
        let id = id.to_string();
        std::thread::spawn(move || {
            if let Some(pid) = pid { winproc::ctrl_break(pid); }
            for _ in 0..50 {
                if job.active() == 0 { break; }
                std::thread::sleep(Duration::from_millis(100));
            }
            if job.active() > 0 { job.terminate(); }
            for _ in 0..20 {
                if job.active() == 0 { break; }
                std::thread::sleep(Duration::from_millis(100));
            }
            let restart = {
                let mut rts = lock(&me.rts);
                let Some(rt) = rts.get_mut(&id) else { return };
                if rt.gen != gen { return; }
                rt.job = None;
                rt.pid = None;
                rt.started_at = None;
                let r = rt.status == Status::Restarting;
                rt.status = Status::Stopped;
                let l = rt.push("sys", "Stopped".into());
                me.emit_log(&id, &l);
                r
            };
            if restart { let _ = me.start(&id); }
            me.wake();
        });
        Ok(())
    }

    #[cfg(not(windows))]
    pub fn stop(self: &Arc<Self>, _id: &str, _then_restart: bool) -> Result<(), String> { Ok(()) }

    /// Stops a service LocalDock did not start. Only called after the user confirmed in the UI.
    #[cfg(windows)]
    pub fn stop_external(self: &Arc<Self>, id: &str, pid: u32) -> Result<(), String> {
        let p = self.project(id)?;
        let port = p.port.ok_or("This project has no port configured")?;
        // Re-verify: only kill the PID that currently owns this project's port.
        let owns = net::listeners().iter().any(|l| l.port == port && l.pid == pid);
        if !owns { return Err(format!("PID {pid} no longer owns port {port}; nothing was stopped.")); }
        winproc::kill_tree(pid)?;
        {
            let mut rts = lock(&self.rts);
            let rt = rts.entry(id.to_string()).or_default();
            let l = rt.push("sys", format!("Stopped external process tree (PID {pid}) on port {port}"));
            self.emit_log(id, &l);
        }
        std::thread::sleep(Duration::from_millis(300));
        self.wake();
        Ok(())
    }

    #[cfg(not(windows))]
    pub fn stop_external(self: &Arc<Self>, _id: &str, _pid: u32) -> Result<(), String> { Ok(()) }

    pub fn start_all(self: &Arc<Self>) -> Vec<String> {
        let ids: Vec<String> = lock(&self.cfg).projects.iter().map(|p| p.id.clone()).collect();
        let mut errors = vec![];
        for id in ids {
            let eligible = lock(&self.rts).get(&id).map(|r| matches!(r.status, Status::Stopped | Status::Error) && !r.managed()).unwrap_or(true);
            if !eligible { continue; }
            if let Err(e) = self.start(&id) {
                let name = self.project(&id).map(|p| p.name).unwrap_or_default();
                errors.push(format!("{name}: {e}"));
            }
        }
        errors
    }

    pub fn stop_all(self: &Arc<Self>) {
        let ids: Vec<String> = lock(&self.rts).iter().filter(|(_, r)| r.managed()).map(|(k, _)| k.clone()).collect();
        for id in ids { let _ = self.stop(&id, false); }
    }

    /// Used at quit: stop everything and wait (bounded) so nothing is orphaned.
    #[cfg(windows)]
    pub fn shutdown(&self) {
        if !lock(&self.cfg).settings.stop_on_exit { return; }
        let jobs: Vec<(Arc<Job>, Option<u32>)> = lock(&self.rts).values().filter_map(|r| r.job.clone().map(|j| (j, r.pid))).collect();
        for (_, pid) in &jobs { if let Some(pid) = pid { winproc::ctrl_break(*pid); } }
        for _ in 0..40 {
            if jobs.iter().all(|(j, _)| j.active() == 0) { break; }
            std::thread::sleep(Duration::from_millis(100));
        }
        for (j, _) in &jobs { j.terminate(); }
    }

    #[cfg(not(windows))]
    pub fn shutdown(&self) {}

    pub fn apply_settings(&self) {
        #[cfg(windows)]
        {
            let on = lock(&self.cfg).settings.stop_on_exit;
            for r in lock(&self.rts).values() { if let Some(j) = &r.job { j.set_kill_on_close(on); } }
        }
    }

    pub fn forget(&self, id: &str) {
        let mut rts = lock(&self.rts);
        if rts.get(id).map(|r| !r.managed()).unwrap_or(false) { rts.remove(id); }
    }

    pub fn logs(&self, id: &str) -> Vec<LogLine> {
        lock(&self.rts).get(id).map(|r| r.logs.iter().cloned().collect()).unwrap_or_default()
    }

    pub fn clear_logs(&self, id: &str) {
        if let Some(r) = lock(&self.rts).get_mut(id) { r.logs.clear(); r.recent_err.clear(); }
    }

    pub fn is_running(&self, id: &str) -> bool { lock(&self.rts).get(id).map(|r| r.managed()).unwrap_or(false) }

    // ---------- monitoring ----------

    /// Event-driven loop: wakes on user actions and network changes, otherwise a slow heartbeat.
    pub fn run_monitor(self: Arc<Self>, rx: Receiver<()>) {
        loop {
            self.tick();
            let busy = lock(&self.rts).values().any(|r| matches!(r.status, Status::Starting | Status::Stopping | Status::Restarting));
            let wait = if busy { Duration::from_millis(600) } else { Duration::from_secs(4) };
            match rx.recv_timeout(wait) {
                Ok(()) => { while rx.try_recv().is_ok() {} }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => return,
            }
        }
    }

    pub fn tick(&self) {
        let (projects, settings) = { let c = lock(&self.cfg); (c.projects.clone(), c.settings.clone()) };
        let ni = net::net_info(&settings.preferred_interface);
        *lock(&self.net) = ni.clone();
        let listeners = net::listeners();
        let by_port = |port: u16| -> (Vec<std::net::IpAddr>, Option<u32>) {
            let ls: Vec<&net::Listener> = listeners.iter().filter(|l| l.port == port).collect();
            (ls.iter().map(|l| l.addr).collect(), ls.first().map(|l| l.pid))
        };

        // Health probes happen outside the lock (they can take a few seconds).
        let mut health: HashMap<String, bool> = HashMap::new();
        {
            let starting: Vec<String> = lock(&self.rts).iter().filter(|(_, r)| r.status == Status::Starting).map(|(k, _)| k.clone()).collect();
            for p in projects.iter().filter(|p| starting.contains(&p.id) && !p.health_url.trim().is_empty()) {
                if let Some(port) = p.port {
                    if !by_port(port).0.is_empty() { health.insert(p.id.clone(), net::http_ok(&health_url(p, port))); }
                }
            }
        }

        let timeout_ms = settings.start_timeout_secs.max(5) * 1000;
        let mut names: HashMap<u32, Option<String>> = HashMap::new();
        {
            let mut rts = lock(&self.rts);
            for p in &projects {
                let rt = rts.entry(p.id.clone()).or_default();
                let (addrs, owner) = p.port.map(by_port).unwrap_or_default();
                rt.listening = !addrs.is_empty();
                rt.bind = net::bind_scope(&addrs);
                rt.listener_pid = owner;
                if rt.managed() {
                    rt.external_name = None;
                    if rt.status == Status::Starting {
                        let elapsed = now_ms().saturating_sub(rt.started_at.unwrap_or(0));
                        let ready = match p.port {
                            None => elapsed > 1500,
                            Some(_) => rt.listening && health.get(&p.id).copied().unwrap_or(true),
                        };
                        if ready {
                            rt.status = Status::Running;
                            rt.message.clear();
                            let msg = match p.port { Some(port) => format!("Ready on port {port}"), None => "Running".into() };
                            let l = rt.push("sys", msg);
                            self.emit_log(&p.id, &l);
                        } else if elapsed > timeout_ms {
                            rt.status = Status::Error;
                            let what = if health.contains_key(&p.id) { "the health check didn\u{2019}t pass" } else { "nothing is listening on the port" };
                            rt.message = format!("Still starting after {}s: {what}. The process is still running; check the logs.", timeout_ms / 1000);
                        }
                    } else if rt.status == Status::Error && rt.listening {
                        // Slow starter finally came up.
                        rt.status = Status::Running;
                        rt.message.clear();
                    }
                } else if rt.listening && !matches!(rt.status, Status::Stopping | Status::Restarting) {
                    let pid = owner.unwrap_or(0);
                    let name = names.entry(pid).or_insert_with(|| net::process_name(pid)).clone();
                    let shown = name.clone().unwrap_or_else(|| "unknown process".into());
                    if runtime_matches(p, name.as_deref()) {
                        rt.status = Status::External;
                        rt.message = format!("Running outside LocalDock ({shown}, PID {pid})");
                    } else {
                        // Something unrelated holds the port: report it, never offer to kill it.
                        rt.status = Status::PortConflict;
                        rt.message = format!("Port {} is in use by {shown} (PID {pid}), which doesn\u{2019}t look like this project. Free the port or change this project\u{2019}s port.", p.port.unwrap_or(0));
                    }
                    rt.external_name = name;
                } else if !rt.listening && matches!(rt.status, Status::External | Status::PortConflict) {
                    rt.status = Status::Stopped;
                    rt.message.clear();
                    rt.external_name = None;
                }
            }
        }
        self.publish(ni);
    }

    pub fn snapshot(&self) -> Snapshot {
        let ni = lock(&self.net).clone();
        self.build(ni)
    }

    fn build(&self, ni: NetInfo) -> Snapshot {
        let (projects, settings) = { let c = lock(&self.cfg); (c.projects.clone(), c.settings.clone()) };
        let rts = lock(&self.rts);
        let mut views = vec![];
        for p in projects {
            let empty = Rt::default();
            let rt = rts.get(&p.id).unwrap_or(&empty);
            let local_url = p.port.map(|port| format!("http://localhost:{port}"));
            let lan_url = match (p.port, &ni.ip) { (Some(port), Some(ip)) => Some(format!("http://{ip}:{port}")), _ => None };
            views.push(View {
                status: rt.status,
                message: rt.message.clone(),
                pid: rt.pid,
                started_at: rt.started_at,
                managed: rt.managed(),
                listening: rt.listening,
                bind: if rt.bind.is_empty() { "none" } else { rt.bind },
                listener_pid: rt.listener_pid,
                external_name: rt.external_name.clone(),
                local_url,
                lan_url,
                project: p,
            });
        }
        let running = views.iter().filter(|v| matches!(v.status, Status::Running | Status::Starting | Status::External)).count();
        Snapshot { projects: views, network: ni, running, config_error: lock(&self.config_error).clone(), settings }
    }

    fn publish(&self, ni: NetInfo) {
        let snap = self.build(ni);
        let mut last = lock(&self.last);
        if last.as_ref() == Some(&snap) { return; }
        (self.on_running)(snap.running);
        let _ = self.app.emit("state", &snap);
        *last = Some(snap);
    }
}

/// Whether the process holding a project's port plausibly *is* that project (same runtime).
/// Languages that compile to arbitrary exe names (Go, Rust, .NET apphost) can't be checked, so they match.
fn runtime_matches(p: &Project, name: Option<&str>) -> bool {
    let Some(n) = name.map(|n| n.to_ascii_lowercase()) else { return true };
    let expected: &[&str] = match p.language.as_str() {
        "Node.js" => &["node.exe", "bun.exe", "deno.exe"],
        "Python" => &["python.exe", "pythonw.exe", "python3.exe", "uvicorn.exe", "gunicorn.exe", "flask.exe"],
        "Java" => &["java.exe", "javaw.exe"],
        "PHP" => &["php.exe", "php-cgi.exe"],
        "Docker" => &["com.docker.backend.exe", "wslrelay.exe", "docker-proxy.exe", "vpnkit.exe", "com.docker.proxy.exe"],
        _ => return true,
    };
    expected.contains(&n.as_str())
}

fn health_url(p: &Project, port: u16) -> String {
    let h = p.health_url.trim();
    if h.starts_with("http://") { h.to_string() } else { format!("http://127.0.0.1:{port}{h}") }
}

fn has_node_modules(dir: &Path) -> bool {
    // npm/yarn workspaces hoist node_modules to an ancestor.
    dir.ancestors().take(4).any(|d| d.join("node_modules").is_dir())
}

/// Resolves a program the way Windows would, without a shell: explicit path, else PATH + executable extensions.
/// Extensionless matches are skipped on purpose (e.g. Node ships a bash `npm` script next to `npm.cmd`).
pub fn resolve_program(cmd: &str, wd: &Path, path: &str) -> Option<PathBuf> {
    let cmd = cmd.trim();
    let has_ext = Path::new(cmd).extension().is_some();
    let exts: &[&str] = if has_ext { &[""] } else { &[".exe", ".cmd", ".bat", ".com"] };
    let try_base = |base: PathBuf| -> Option<PathBuf> {
        exts.iter().map(|e| PathBuf::from(format!("{}{}", base.display(), e))).find(|c| c.is_file())
    };
    if cmd.contains('\\') || cmd.contains('/') {
        let p = Path::new(cmd);
        return try_base(if p.is_absolute() { p.to_path_buf() } else { wd.join(p) });
    }
    path.split(';').filter(|d| !d.trim().is_empty()).find_map(|d| try_base(Path::new(d.trim()).join(cmd)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_cmd_shims_not_bash_scripts() {
        let dir = std::env::temp_dir().join(format!("ld-res-{}", crate::config::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("tool"), "#!/bin/sh").unwrap();
        assert!(resolve_program("tool", &dir, &dir.display().to_string()).is_none());
        std::fs::write(dir.join("tool.cmd"), "@echo off").unwrap();
        assert_eq!(resolve_program("tool", &dir, &dir.display().to_string()).unwrap(), dir.join("tool.cmd"));
        assert!(resolve_program("definitely-not-a-real-program-xyz", &dir, "").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn external_vs_conflict() {
        let node = Project { language: "Node.js".into(), ..Default::default() };
        assert!(runtime_matches(&node, Some("NODE.EXE")));
        assert!(!runtime_matches(&node, Some("java.exe")));
        let go = Project { language: "Go".into(), ..Default::default() };
        assert!(runtime_matches(&go, Some("myapi.exe")));
    }
}
