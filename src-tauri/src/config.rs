//! Project registry + settings, persisted as one JSON file in the app config dir.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    /// Project root (used for "Open folder" and as default working dir).
    pub dir: String,
    /// Working directory; empty = `dir`.
    pub cwd: String,
    /// Program to run (resolved on PATH, never through a shell), e.g. `npm`.
    pub command: String,
    pub args: Vec<String>,
    pub port: Option<u16>,
    /// If set, injected as HOST env var (projects that read HOST will bind to it).
    pub host: String,
    /// Optional .env-style file whose variables are injected into the process.
    pub env_file: String,
    /// Extra environment variables.
    pub env: BTreeMap<String, String>,
    /// Optional directory prepended to PATH (a specific Node install, a venv's Scripts dir...).
    pub runtime_path: String,
    /// Health check: a path like `/health` (probed on 127.0.0.1:port) or a full http:// URL.
    pub health_url: String,
    pub auto_start: bool,
    pub restart_on_crash: bool,
    pub pinned: bool,
    pub language: String,
    pub framework: String,
    /// Discovery notes shown to the user (warnings, assumptions).
    pub notes: Vec<String>,
}

impl Project {
    pub fn work_dir(&self) -> PathBuf {
        if self.cwd.trim().is_empty() {
            PathBuf::from(&self.dir)
        } else {
            let c = Path::new(&self.cwd);
            if c.is_absolute() { c.to_path_buf() } else { Path::new(&self.dir).join(c) }
        }
    }

    pub fn env_file_path(&self) -> Option<PathBuf> {
        let f = self.env_file.trim();
        if f.is_empty() { return None; }
        let p = Path::new(f);
        Some(if p.is_absolute() { p.to_path_buf() } else { self.work_dir().join(p) })
    }

    /// Validation at the trust boundary (data comes from the UI / discovery).
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() { return Err("Name is required".into()); }
        if self.command.trim().is_empty() { return Err("Startup command is required".into()); }
        let dir = Path::new(&self.dir);
        if !dir.is_absolute() { return Err("Project directory must be an absolute path".into()); }
        if !dir.is_dir() { return Err(format!("Directory not found: {}", self.dir)); }
        let bad = |s: &str| s.contains('\0') || s.contains('\n') || s.contains('\r');
        if bad(&self.command) || self.args.iter().any(|a| bad(a)) {
            return Err("Command and arguments cannot contain line breaks".into());
        }
        for (k, v) in &self.env {
            if k.is_empty() || k.contains('=') || bad(k) || v.contains('\0') {
                return Err(format!("Invalid environment variable: {k:?}"));
            }
        }
        if let Some(0) = self.port { return Err("Port must be between 1 and 65535".into()); }
        let h = self.health_url.trim();
        if !h.is_empty() && !h.starts_with('/') && !h.starts_with("http://") {
            return Err("Health check must be a path like /health or an http:// URL".into());
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Stop managed processes when LocalDock quits (also enforced by the job object if LocalDock crashes).
    pub stop_on_exit: bool,
    pub scan_roots: Vec<String>,
    /// Seconds to wait for the port to open before reporting a startup failure.
    pub start_timeout_secs: u64,
    /// Network interface (friendly name) to use for LAN URLs; empty = automatic.
    pub preferred_interface: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self { stop_on_exit: true, scan_roots: vec![], start_timeout_secs: 90, preferred_interface: String::new() }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub projects: Vec<Project>,
    pub settings: Settings,
}

pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self { Self { path: dir.join("config.json") } }

    /// Loads config. A corrupt file is moved aside (never silently overwritten) and an error is returned with defaults.
    pub fn load(&self) -> (Config, Option<String>) {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(_) => return (Config { version: 1, ..Default::default() }, None),
        };
        match serde_json::from_str::<Config>(&text) {
            Ok(c) => (c, None),
            Err(e) => {
                let backup = self.path.with_file_name(format!("config.corrupt-{}.json", now_ms()));
                let _ = std::fs::rename(&self.path, &backup);
                (
                    Config { version: 1, ..Default::default() },
                    Some(format!("The configuration file was corrupt ({e}). It was kept as {} and defaults were loaded.", backup.display())),
                )
            }
        }
    }

    /// Atomic save: write to a temp file, then rename over the old one.
    pub fn save(&self, cfg: &Config) -> Result<(), String> {
        if let Some(dir) = self.path.parent() { std::fs::create_dir_all(dir).map_err(|e| e.to_string())?; }
        let tmp = self.path.with_extension("json.tmp");
        let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }
}

/// Parses a .env file into key/value pairs (comments, `export`, and simple quotes handled).
pub fn parse_env_file(text: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') { continue; }
        let l = l.strip_prefix("export ").unwrap_or(l);
        let Some((k, v)) = l.split_once('=') else { continue };
        let k = k.trim();
        if k.is_empty() || k.contains(' ') { continue; }
        let mut v = v.trim();
        let quoted = v.len() >= 2 && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\'')));
        if quoted {
            v = &v[1..v.len() - 1];
        } else if let Some(i) = v.find(" #") {
            v = v[..i].trim_end();
        }
        out.push((k.to_string(), v.to_string()));
    }
    out
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn new_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    format!("p{:x}{:x}", now_ms(), N.fetch_add(1, Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_parsing() {
        let v = parse_env_file("# c\nPORT=4100\nexport HOST=0.0.0.0\nA=\"x y\"\nB=1 # note\n bad line\n");
        let want: Vec<(String, String)> = [("PORT", "4100"), ("HOST", "0.0.0.0"), ("A", "x y"), ("B", "1")]
            .iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        assert_eq!(v, want);
    }

    #[test]
    fn corrupt_config_is_moved_aside() {
        let dir = std::env::temp_dir().join(format!("ld-test-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.json"), "{not json").unwrap();
        let s = Store::new(dir.clone());
        let (c, err) = s.load();
        assert!(err.is_some() && c.projects.is_empty());
        assert!(!dir.join("config.json").exists());
        s.save(&c).unwrap();
        assert!(s.load().1.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn validation_rejects_bad_input() {
        let mut p = Project { name: "x".into(), command: "npm".into(), dir: std::env::temp_dir().display().to_string(), ..Default::default() };
        assert!(p.validate().is_ok());
        p.args = vec!["a\nb".into()];
        assert!(p.validate().is_err());
        p.args.clear();
        p.dir = "relative".into();
        assert!(p.validate().is_err());
    }
}
