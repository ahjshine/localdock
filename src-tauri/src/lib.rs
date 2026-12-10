mod config;
mod discovery;
mod engine;
mod logs;
mod net;
#[cfg(windows)]
mod winproc;

use config::{Project, Settings};
use engine::{Engine, Snapshot};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, RunEvent, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_opener::OpenerExt;

type Eng<'a> = State<'a, Arc<Engine>>;

// ---------- commands ----------

#[tauri::command]
fn get_state(e: Eng) -> Snapshot { e.snapshot() }

#[tauri::command]
fn refresh(e: Eng) -> Snapshot { e.tick(); e.snapshot() }

#[tauri::command]
fn start_project(e: Eng, id: String) -> Result<(), String> { e.inner().start(&id) }

#[tauri::command]
fn stop_project(e: Eng, id: String) -> Result<(), String> { e.inner().stop(&id, false) }

#[tauri::command]
fn restart_project(e: Eng, id: String) -> Result<(), String> { e.inner().stop(&id, true) }

#[tauri::command]
fn stop_external(e: Eng, id: String, pid: u32) -> Result<(), String> { e.inner().stop_external(&id, pid) }

#[tauri::command]
fn start_all(e: Eng) -> Vec<String> { e.inner().start_all() }

#[tauri::command]
fn stop_all(e: Eng) { e.inner().stop_all() }

#[tauri::command]
fn save_project(e: Eng, mut project: Project) -> Result<Project, String> {
    project.name = project.name.trim().to_string();
    project.command = project.command.trim().to_string();
    project.args.retain(|a| !a.is_empty());
    project.validate()?;
    {
        let mut c = e.cfg.lock().map_err(|x| x.to_string())?;
        if project.id.is_empty() {
            project.id = config::new_id();
            c.projects.push(project.clone());
        } else if let Some(slot) = c.projects.iter_mut().find(|p| p.id == project.id) {
            *slot = project.clone();
        } else {
            c.projects.push(project.clone());
        }
    }
    e.save_config()?;
    e.wake();
    Ok(project)
}

#[tauri::command]
fn add_projects(e: Eng, projects: Vec<Project>) -> Result<usize, String> {
    let mut added = 0;
    {
        let mut c = e.cfg.lock().map_err(|x| x.to_string())?;
        for mut p in projects {
            if p.validate().is_err() { continue; }
            if c.projects.iter().any(|x| x.dir.eq_ignore_ascii_case(&p.dir) && x.args == p.args) { continue; }
            p.id = config::new_id();
            c.projects.push(p);
            added += 1;
        }
    }
    e.save_config()?;
    e.wake();
    Ok(added)
}

#[tauri::command]
fn remove_project(e: Eng, id: String) -> Result<(), String> {
    // Only removes the registry entry; project files are never touched.
    if e.is_running(&id) { return Err("Stop the project before removing it.".into()); }
    e.cfg.lock().map_err(|x| x.to_string())?.projects.retain(|p| p.id != id);
    e.forget(&id);
    e.save_config()?;
    e.wake();
    Ok(())
}

#[tauri::command]
fn reorder(e: Eng, ids: Vec<String>) -> Result<(), String> {
    {
        let mut c = e.cfg.lock().map_err(|x| x.to_string())?;
        c.projects.sort_by_key(|p| ids.iter().position(|i| *i == p.id).unwrap_or(usize::MAX));
    }
    e.save_config()?;
    e.wake();
    Ok(())
}

#[tauri::command]
fn set_pinned(e: Eng, id: String, pinned: bool) -> Result<(), String> {
    if let Some(p) = e.cfg.lock().map_err(|x| x.to_string())?.projects.iter_mut().find(|p| p.id == id) { p.pinned = pinned; }
    e.save_config()?;
    e.wake();
    Ok(())
}

#[tauri::command]
fn save_settings(e: Eng, settings: Settings) -> Result<(), String> {
    e.cfg.lock().map_err(|x| x.to_string())?.settings = settings;
    e.save_config()?;
    e.apply_settings();
    e.wake();
    Ok(())
}

#[tauri::command]
fn dismiss_config_error(e: Eng) {
    if let Ok(mut g) = e.config_error.lock() { *g = None; }
    e.wake();
}

#[tauri::command]
fn get_logs(e: Eng, id: String) -> Vec<logs::LogLine> { e.logs(&id) }

#[tauri::command]
fn clear_logs(e: Eng, id: String) { e.clear_logs(&id) }

#[tauri::command]
fn export_logs(e: Eng, id: String, path: String) -> Result<(), String> {
    let text: String = e.logs(&id).iter().map(|l| format!("{} [{}] {}\n", l.ts, l.stream, l.text)).collect();
    std::fs::write(path, text).map_err(|x| x.to_string())
}

#[tauri::command]
async fn discover(e: Eng<'_>, root: String) -> Result<discovery::Report, String> {
    let path = std::path::PathBuf::from(&root);
    if !path.is_dir() { return Err(format!("Not a folder: {root}")); }
    {
        let mut c = e.cfg.lock().map_err(|x| x.to_string())?;
        if !c.settings.scan_roots.iter().any(|r| r.eq_ignore_ascii_case(&root)) { c.settings.scan_roots.push(root.clone()); }
    }
    e.save_config()?;
    tauri::async_runtime::spawn_blocking(move || discovery::discover(&path)).await.map_err(|x| x.to_string())
}

#[tauri::command]
async fn rescan(e: Eng<'_>) -> Result<Vec<discovery::Report>, String> {
    let roots = e.cfg.lock().map_err(|x| x.to_string())?.settings.scan_roots.clone();
    tauri::async_runtime::spawn_blocking(move || {
        roots.iter().filter(|r| std::path::Path::new(r).is_dir()).map(|r| discovery::discover(std::path::Path::new(r))).collect()
    }).await.map_err(|x| x.to_string())
}

#[tauri::command]
fn open_url(app: AppHandle, url: String) -> Result<(), String> {
    if !url.starts_with("http://") && !url.starts_with("https://") { return Err("Only http(s) URLs can be opened".into()); }
    app.opener().open_url(url, None::<&str>).map_err(|x| x.to_string())
}

#[tauri::command]
fn open_folder(app: AppHandle, e: Eng, id: String) -> Result<(), String> {
    let p = e.project(&id)?;
    app.opener().open_path(p.dir, None::<&str>).map_err(|x| x.to_string())
}

#[tauri::command]
fn open_manager(app: AppHandle, view: String) { show_manager(&app, &view); }

#[tauri::command]
fn hide_popup(app: AppHandle) {
    if let Some(w) = app.get_webview_window("popup") { let _ = w.hide(); }
}

#[tauri::command]
fn quit(app: AppHandle) { quit_app(&app); }

// ---------- windows & tray ----------

static LAST_HIDE: AtomicU64 = AtomicU64::new(0);
static PENDING_VIEW: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

#[tauri::command]
fn take_view() -> String { PENDING_VIEW.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default() }

fn show_popup(app: &AppHandle, anchor: Option<tauri::Rect>) {
    let Some(w) = app.get_webview_window("popup") else { return };
    let scale = w.scale_factor().unwrap_or(1.0);
    let size = w.outer_size().unwrap_or(tauri::PhysicalSize::new(400, 580));
    let (ax, ay, aw, ah) = match anchor {
        Some(r) => {
            let p = r.position.to_physical::<i32>(scale);
            let s = r.size.to_physical::<i32>(scale);
            (p.x, p.y, s.width, s.height)
        }
        None => (i32::MAX, i32::MAX, 0, 0),
    };
    let monitor = if anchor.is_some() { app.monitor_from_point(ax as f64, ay as f64).ok().flatten() } else { None }
        .or_else(|| app.primary_monitor().ok().flatten());
    let margin = (12.0 * scale) as i32;
    let (mut x, mut y) = (ax + aw / 2 - size.width as i32 / 2, ay - size.height as i32 - margin);
    if let Some(m) = monitor {
        let wa = m.work_area();
        let (wx, wy, ww, wh) = (wa.position.x, wa.position.y, wa.size.width as i32, wa.size.height as i32);
        if anchor.is_none() {
            // No tray rect (e.g. second launch): bottom-right corner of the work area.
            x = wx + ww - size.width as i32 - margin;
            y = wy + wh - size.height as i32 - margin;
        } else if ay < wy + wh / 2 {
            y = ay + ah + margin; // taskbar at the top
        }
        if ax < wx + (ww / 4) && ax != i32::MAX && aw > 0 && ay > wy && ay < wy + wh {
            x = ax + aw + margin; // taskbar on the left
        }
        x = x.clamp(wx + margin, wx + ww - size.width as i32 - margin);
        y = y.clamp(wy + margin, wy + wh - size.height as i32 - margin);
    }
    let _ = w.set_position(PhysicalPosition::new(x, y));
    let _ = w.show();
    let _ = w.set_focus();
    let _ = w.emit("popup-shown", ());
}

fn toggle_popup(app: &AppHandle, anchor: Option<tauri::Rect>) {
    let Some(w) = app.get_webview_window("popup") else { return };
    // Clicking the tray icon blurs (and hides) the popup first; don't immediately reopen it.
    if config::now_ms().saturating_sub(LAST_HIDE.load(Ordering::Relaxed)) < 250 { return; }
    if w.is_visible().unwrap_or(false) { let _ = w.hide(); } else { show_popup(app, anchor); }
}

fn show_manager(app: &AppHandle, view: &str) {
    if let Some(p) = app.get_webview_window("popup") { let _ = p.hide(); }
    if let Some(w) = app.get_webview_window("manager") {
        let _ = w.emit("navigate", view.to_string());
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    // Created on demand and destroyed on close, so it costs no memory while idle.
    // Built from a separate thread: on Windows, creating a webview inside a sync command or event handler deadlocks.
    // The new window asks for its initial view via `take_view` (URL fragments aren't reliably kept).
    if let Ok(mut v) = PENDING_VIEW.lock() { *v = view.to_string(); }
    let app = app.clone();
    std::thread::spawn(move || {
        let _ = WebviewWindowBuilder::new(&app, "manager", WebviewUrl::App("index.html".into()))
            .title("LocalDock")
            .inner_size(980.0, 680.0)
            .min_inner_size(720.0, 480.0)
            .center()
            .build();
    });
}

fn quit_app(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        if let Some(e) = app.try_state::<Arc<Engine>>() { e.shutdown(); }
        app.exit(0);
    });
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let autostart_on = app.autolaunch().is_enabled().unwrap_or(false);
    let open = MenuItem::with_id(app, "open", "Open LocalDock", true, None::<&str>)?;
    let manager = MenuItem::with_id(app, "manager", "Manage Projects\u{2026}", true, None::<&str>)?;
    let start_all = MenuItem::with_id(app, "start_all", "Start All", true, None::<&str>)?;
    let stop_all = MenuItem::with_id(app, "stop_all", "Stop All", true, None::<&str>)?;
    let autostart = CheckMenuItem::with_id(app, "autostart", "Start with Windows", true, autostart_on, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "Settings\u{2026}", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit LocalDock", true, None::<&str>)?;
    let sep = || PredefinedMenuItem::separator(app);
    let menu = Menu::with_items(app, &[&open, &manager, &sep()?, &start_all, &stop_all, &sep()?, &autostart, &settings, &sep()?, &quit])?;
    let autostart_item = autostart.clone();

    TrayIconBuilder::with_id("main")
        .icon(app.default_window_icon().cloned().expect("app icon"))
        .tooltip("LocalDock")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, ev| {
            let e = app.state::<Arc<Engine>>();
            match ev.id().as_ref() {
                "open" => show_popup(app, app.tray_by_id("main").and_then(|t| t.rect().ok().flatten())),
                "manager" => show_manager(app, "projects"),
                "settings" => show_manager(app, "settings"),
                "start_all" => { e.inner().start_all(); }
                "stop_all" => e.inner().stop_all(),
                "autostart" => {
                    let al = app.autolaunch();
                    let on = al.is_enabled().unwrap_or(false);
                    let _ = if on { al.disable() } else { al.enable() };
                    let _ = autostart_item.set_checked(al.is_enabled().unwrap_or(false));
                    let _ = app.emit("autostart-changed", ());
                }
                "quit" => quit_app(app),
                _ => {}
            }
        })
        .on_tray_icon_event(|tray, ev| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, rect, .. } = ev {
                toggle_popup(tray.app_handle(), Some(rect));
            }
        })
        .build(app)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // CLI: `localdock --discover <dir> --out <file.json>` writes a discovery report and exits (used for the initial report).
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--discover") {
        let root = args.get(i + 1).cloned().unwrap_or_else(|| ".".into());
        let report = discovery::discover(std::path::Path::new(&root));
        let json = serde_json::to_string_pretty(&report).unwrap_or_default();
        match args.iter().position(|a| a == "--out").and_then(|j| args.get(j + 1)) {
            Some(out) => { let _ = std::fs::write(out, json); }
            None => println!("{json}"),
        }
        return;
    }

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_popup(app, app.tray_by_id("main").and_then(|t| t.rect().ok().flatten()));
        }))
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--autostart"])))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let handle = app.handle().clone();
            let dir = app.path().app_config_dir()?;
            let tray_handle = handle.clone();
            let on_running = Box::new(move |n: usize| {
                if let Some(t) = tray_handle.tray_by_id("main") {
                    let tip = match n { 0 => "LocalDock \u{2014} nothing running".to_string(), 1 => "LocalDock \u{2014} 1 running".into(), n => format!("LocalDock \u{2014} {n} running") };
                    let _ = t.set_tooltip(Some(tip));
                }
            });
            let (engine, rx) = Engine::new(handle.clone(), config::Store::new(dir), on_running);
            app.manage(engine.clone());
            build_tray(&handle)?;

            static ENGINE: std::sync::OnceLock<Arc<Engine>> = std::sync::OnceLock::new();
            let _ = ENGINE.set(engine.clone());
            net::watch_changes(|| { if let Some(e) = ENGINE.get() { e.wake(); } });

            let mon = engine.clone();
            std::thread::spawn(move || {
                mon.tick(); // detect externally running services before auto-starting anything
                let auto: Vec<String> = mon.cfg.lock().map(|c| c.projects.iter().filter(|p| p.auto_start).map(|p| p.id.clone()).collect()).unwrap_or_default();
                for id in auto { let _ = mon.start(&id); }
                mon.run_monitor(rx);
            });
            Ok(())
        })
        .on_window_event(|w, ev| {
            if w.label() == "popup" {
                if let WindowEvent::Focused(false) = ev {
                    let _ = w.hide();
                    LAST_HIDE.store(config::now_ms(), Ordering::Relaxed);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_state, refresh, start_project, stop_project, restart_project, stop_external, start_all, stop_all,
            save_project, add_projects, remove_project, reorder, set_pinned, save_settings, dismiss_config_error,
            get_logs, clear_logs, export_logs, discover, rescan, open_url, open_folder, open_manager, take_view, hide_popup, quit
        ])
        .build(tauri::generate_context!())
        .expect("error while building LocalDock");

    app.run(|app, ev| match ev {
        // Closing windows must not quit a tray app; only explicit Quit (exit code set) does.
        RunEvent::ExitRequested { api, code, .. } if code.is_none() => api.prevent_exit(),
        RunEvent::Exit => {
            if let Some(e) = app.try_state::<Arc<Engine>>() { e.shutdown(); }
        }
        _ => {}
    });
}
