//! Read-only project discovery. Never executes anything, never writes into projects,
//! and only reads PORT/HOST from env files (other values are never copied).
use crate::config::{parse_env_file, Project};
use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub project: Project,
    /// "verified": command + port come from the project's own files and deps are installed. "review": needs a look.
    pub confidence: &'static str,
    pub running: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct Skipped {
    pub dir: String,
    pub reason: String,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Report {
    pub root: String,
    pub candidates: Vec<Candidate>,
    pub skipped: Vec<Skipped>,
}

const IGNORE: &[&str] = &[
    "node_modules", "target", "dist", "build", "out", "bin", "obj", "venv", "env", "__pycache__", "coverage",
    "vendor", "android", "ios", "Pods", "DerivedData", "tmp", "temp", "logs",
];
const MAX_DEPTH: usize = 5;

pub fn discover(root: &Path) -> Report {
    let mut r = Report { root: root.display().to_string(), ..Default::default() };
    let listening: Vec<u16> = crate::net::listeners().iter().map(|l| l.port).collect();
    walk(root, 0, &mut r);
    for c in &mut r.candidates {
        c.running = c.project.port.map(|p| listening.contains(&p)).unwrap_or(false);
    }
    r.candidates.sort_by(|a, b| a.project.dir.to_lowercase().cmp(&b.project.dir.to_lowercase()));
    r
}

fn walk(dir: &Path, depth: usize, r: &mut Report) {
    analyze(dir, r);
    if depth >= MAX_DEPTH { return; }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut subs: Vec<PathBuf> = rd
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir() && !t.is_symlink()).unwrap_or(false))
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            !n.starts_with('.') && !IGNORE.iter().any(|i| i.eq_ignore_ascii_case(n))
        })
        .collect();
    subs.sort();
    for s in subs { walk(&s, depth + 1, r); }
}

fn read(p: &Path) -> Option<String> {
    let m = std::fs::metadata(p).ok()?;
    if !m.is_file() || m.len() > 512 * 1024 { return None; }
    std::fs::read_to_string(p).ok()
}

fn env_value(dir: &Path, file: &str, key: &str) -> Option<String> {
    let text = read(&dir.join(file))?;
    parse_env_file(&text).into_iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v).filter(|v| !v.is_empty())
}

fn base(dir: &Path, name: &str, language: &str, framework: &str) -> Project {
    Project {
        id: crate::config::new_id(),
        name: name.to_string(),
        dir: dir.display().to_string(),
        language: language.into(),
        framework: framework.into(),
        ..Default::default()
    }
}

fn analyze(dir: &Path, r: &mut Report) {
    let has = |f: &str| dir.join(f).is_file();
    let dirname = dir.file_name().and_then(|n| n.to_str()).unwrap_or("project").to_string();
    let compose = ["docker-compose.yml", "docker-compose.yaml", "compose.yaml", "compose.yml"].into_iter().find(|f| has(f));

    let found = if has("package.json") {
        node(dir, &dirname, r)
    } else if has("manage.py") || has("requirements.txt") || has("pyproject.toml") {
        python(dir, &dirname, r)
    } else if has("go.mod") {
        Some(simple(dir, &dirname, "Go", "Go", "go", &["run", "."], 8080))
    } else if has("Cargo.toml") {
        rust(dir, &dirname)
    } else if has("pom.xml") || has("build.gradle") || has("build.gradle.kts") {
        java(dir, &dirname)
    } else if let Some(csproj) = first_with_ext(dir, "csproj") {
        dotnet(dir, &dirname, &csproj)
    } else if has("artisan") {
        let mut p = simple(dir, &dirname, "PHP", "Laravel", "php", &["artisan", "serve", "--host=0.0.0.0", "--port=8000"], 8000);
        p.0.notes.push("php artisan serve binds to the host given in the arguments.".into());
        Some(p)
    } else {
        None
    };

    match (found, compose) {
        (Some((mut p, conf)), Some(c)) => {
            p.notes.push(format!("{c} is present; services it defines (databases, caches) may need to be running first."));
            r.candidates.push(Candidate { project: p, confidence: conf, running: false });
        }
        (Some((p, conf)), None) => r.candidates.push(Candidate { project: p, confidence: conf, running: false }),
        (None, Some(c)) if !has("package.json") => {
            let text = read(&dir.join(c)).unwrap_or_default();
            let mut p = base(dir, &dirname, "Docker", "Docker Compose");
            p.command = "docker".into();
            p.args = vec!["compose".into(), "up".into()];
            p.port = compose_port(&text);
            p.notes.push("Stopping sends Ctrl+Break, which makes docker compose stop its containers.".into());
            if p.port.is_none() { p.notes.push("No published port found in the compose file.".into()); }
            r.candidates.push(Candidate { project: p, confidence: "review", running: false });
        }
        _ => {}
    }
}

type Found = (Project, &'static str);

fn simple(dir: &Path, name: &str, lang: &str, fw: &str, cmd: &str, args: &[&str], default_port: u16) -> Found {
    let mut p = base(dir, name, lang, fw);
    p.command = cmd.into();
    p.args = args.iter().map(|s| s.to_string()).collect();
    let env_port = env_value(dir, ".env", "PORT").and_then(|v| v.parse().ok());
    p.port = env_port.or(Some(default_port));
    if env_port.is_none() { p.notes.push(format!("Port {default_port} is the framework default; confirm it.")); }
    (p, "review")
}

const SERVER_FW: &[(&str, &str)] = &[
    ("@nestjs/core", "NestJS"), ("fastify", "Fastify"), ("express", "Express"), ("koa", "Koa"), ("@hapi/hapi", "hapi"),
    ("hono", "Hono"), ("@apollo/server", "Apollo"), ("apollo-server", "Apollo"), ("@adonisjs/core", "AdonisJS"),
    ("json-server", "json-server"), ("restify", "Restify"), ("@feathersjs/feathers", "Feathers"),
];
const FRONTEND: &[&str] = &["next", "vite", "react-scripts", "@angular/core", "nuxt", "expo", "react-native", "@sveltejs/kit", "gatsby", "astro"];

fn node(dir: &Path, dirname: &str, r: &mut Report) -> Option<Found> {
    let pkg: Value = serde_json::from_str(&read(&dir.join("package.json"))?).ok()?;
    let deps = |k: &str| pkg.get("dependencies").and_then(|d| d.get(k)).is_some() || pkg.get("devDependencies").and_then(|d| d.get(k)).is_some();
    let fw = SERVER_FW.iter().find(|(k, _)| deps(k)).map(|(_, v)| *v);
    let skip = |r: &mut Report, why: &str| r.skipped.push(Skipped { dir: dir.display().to_string(), reason: why.into() });
    let Some(fw) = fw else {
        if FRONTEND.iter().any(|f| deps(f)) { skip(r, "Frontend or mobile app (no server framework)"); }
        else if pkg.get("workspaces").is_some() || dir.join("pnpm-workspace.yaml").is_file() { skip(r, "Monorepo root; its packages are scanned individually"); }
        else { skip(r, "Node package without a server framework"); }
        return None;
    };
    let scripts = pkg.get("scripts").and_then(|s| s.as_object());
    let script = ["dev", "start:dev", "start", "serve"].into_iter().find(|s| scripts.map(|m| m.contains_key(*s)).unwrap_or(false));
    let pm = if dir.join("pnpm-lock.yaml").is_file() { "pnpm" } else if dir.join("yarn.lock").is_file() { "yarn" } else { "npm" };
    let raw = pkg.get("name").and_then(|n| n.as_str()).unwrap_or(dirname);
    let short = raw.rsplit('/').next().unwrap_or(raw);
    // Generic names ("api", "server") get the parent folder for context: platform/api -> "Platform Api".
    let display = if ["api", "server", "backend", "app", "service"].contains(&short.to_ascii_lowercase().as_str()) {
        let parent = dir.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or("");
        format!("{parent}-{short}")
    } else { raw.to_string() };
    let mut p = base(dir, &pretty_name(&display, dirname), "Node.js", fw);
    let mut verified = true;
    match script {
        Some(s) => {
            p.command = pm.into();
            p.args = if pm == "yarn" { vec![s.into()] } else { vec!["run".into(), s.into()] };
            let body = scripts.and_then(|m| m.get(s)).and_then(|v| v.as_str()).unwrap_or("");
            if s == "start" && body.contains("dist/") {
                p.notes.push("The start script runs built output (dist/); run the build first or switch to a dev script.".into());
                verified = false;
            }
        }
        None => {
            let main = pkg.get("main").and_then(|m| m.as_str()).unwrap_or("index.js");
            p.command = "node".into();
            p.args = vec![main.into()];
            p.notes.push("No dev/start script; launching the main file with node.".into());
            verified = false;
        }
    }

    // Port: .env > source default > .env.example > framework default.
    if let Some(v) = env_value(dir, ".env", "PORT").and_then(|v| v.parse().ok()) {
        p.port = Some(v);
    } else if let Some(v) = source_port(dir) {
        p.port = Some(v);
        p.notes.push(format!("Port {v} comes from the default in the source code."));
    } else if let Some(v) = env_value(dir, ".env.example", "PORT").and_then(|v| v.parse().ok()) {
        p.port = Some(v);
        p.notes.push(format!("Port {v} comes from .env.example."));
        verified = false;
    } else {
        p.port = Some(3000);
        p.notes.push("No port found; assumed 3000.".into());
        verified = false;
    }
    if let Some(h) = env_value(dir, ".env", "HOST") {
        if h == "127.0.0.1" || h == "localhost" { p.notes.push(format!("HOST={h} in .env: only reachable from this PC. Set the host to 0.0.0.0 for LAN access.")); }
    }
    if !dir.join(".env").is_file() && dir.join(".env.example").is_file() {
        p.notes.push(".env is missing. Copy .env.example to .env and fill it in before starting.".into());
        verified = false;
    }
    if !dir.ancestors().take(4).any(|d| d.join("node_modules").is_dir()) {
        p.notes.push(format!("Dependencies aren't installed. Run \u{201c}{pm} install\u{201d} first."));
        verified = false;
    }
    if let Some(readme) = read(&dir.join("README.md")) {
        if let (Some(port), Some(rp)) = (p.port, readme_port(&readme)) {
            if rp != port { p.notes.push(format!("README mentions port {rp}; configuration says {port}.")); }
        }
    }
    Some((p, if verified { "verified" } else { "review" }))
}

fn pretty_name(pkg_name: &str, dirname: &str) -> String {
    let n = pkg_name.rsplit('/').next().unwrap_or(dirname);
    n.split(['-', '_']).filter(|w| !w.is_empty()).map(|w| {
        let mut c = w.chars();
        match c.next() { Some(f) => f.to_uppercase().collect::<String>() + c.as_str(), None => String::new() }
    }).collect::<Vec<_>>().join(" ")
}

/// Finds `PORT || 3000`, `PORT ?? 3000`, `PORT: z...default(4000)`, `get('PORT', 3000)` style defaults.
fn source_port(dir: &Path) -> Option<u16> {
    let subdirs = [".", "src", "src/config", "config", "src/configs", "src/utils", "src/lib"];
    for sd in subdirs {
        let Ok(rd) = std::fs::read_dir(dir.join(sd)) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("");
            if !["js", "ts", "mjs", "cjs"].contains(&ext) { continue; }
            if let Some(t) = read(&p) { if let Some(port) = port_in_source(&t) { return Some(port); } }
        }
    }
    None
}

pub fn port_in_source(t: &str) -> Option<u16> {
    let mut from = 0;
    while let Some(i) = t[from..].find("PORT") {
        let s = from + i + 4;
        from = s;
        let end = (s + 90).min(t.len());
        let Some(window) = t.get(s..end) else { continue };
        let window = window.split('\n').next().unwrap_or("");
        for marker in ["||", "??", "default(", ","] {
            if let Some(j) = window.find(marker) {
                let digits: String = window[j + marker.len()..].trim_start().trim_start_matches(['\'', '"']).chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(n) = digits.parse::<u16>() { if n >= 80 { return Some(n); } }
            }
        }
    }
    None
}

/// First `localhost:<port>` in a README that isn't a well-known database/cache port.
fn readme_port(t: &str) -> Option<u16> {
    const DB: &[u16] = &[5432, 5433, 3306, 6379, 27017, 1433, 9200, 5672, 11211];
    t.match_indices("localhost:").find_map(|(i, _)| {
        let n: u16 = t[i + 10..].chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok()?;
        (!DB.contains(&n)).then_some(n)
    })
}

fn compose_port(t: &str) -> Option<u16> {
    // first "- "8080:80"" style mapping: host port is the number before the first colon
    t.lines().map(|l| l.trim().trim_start_matches('-').trim().trim_matches(['"', '\''])).find_map(|l| {
        let (a, b) = l.split_once(':')?;
        if b.chars().next()?.is_ascii_digit() { a.rsplit(':').next()?.parse::<u16>().ok() } else { None }
    })
}

fn venv_python(dir: &Path) -> Option<PathBuf> {
    [".venv", "venv", "env"].iter().map(|v| dir.join(v).join("Scripts").join("python.exe")).find(|p| p.is_file())
}

fn python(dir: &Path, dirname: &str, r: &mut Report) -> Option<Found> {
    let reqs = format!("{}{}", read(&dir.join("requirements.txt")).unwrap_or_default(), read(&dir.join("pyproject.toml")).unwrap_or_default()).to_lowercase();
    let venv = venv_python(dir);
    let py = venv.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "python".into());
    let mut p = base(dir, &pretty_name(dirname, dirname), "Python", "");
    p.command = py;
    let port;
    if dir.join("manage.py").is_file() {
        p.framework = "Django".into();
        port = env_value(dir, ".env", "PORT").and_then(|v| v.parse().ok()).unwrap_or(8000);
        p.args = vec!["manage.py".into(), "runserver".into(), format!("0.0.0.0:{port}")];
        p.notes.push("Django only answers LAN requests for hosts listed in ALLOWED_HOSTS.".into());
    } else if reqs.contains("fastapi") {
        p.framework = "FastAPI".into();
        let module = ["main.py", "app/main.py", "src/main.py", "app.py", "api/main.py"].iter()
            .find(|f| read(&dir.join(f)).map(|t| t.contains("FastAPI(")).unwrap_or(false))
            .map(|f| f.trim_end_matches(".py").replace('/', "."));
        let Some(module) = module else {
            r.skipped.push(Skipped { dir: dir.display().to_string(), reason: "FastAPI project, but no module creating FastAPI() was found".into() });
            return None;
        };
        port = env_value(dir, ".env", "PORT").and_then(|v| v.parse().ok()).unwrap_or(8000);
        p.args = vec!["-m".into(), "uvicorn".into(), format!("{module}:app"), "--host".into(), "0.0.0.0".into(), "--port".into(), port.to_string(), "--reload".into()];
    } else if reqs.contains("flask") {
        p.framework = "Flask".into();
        let app = ["app.py", "wsgi.py", "main.py"].iter().find(|f| read(&dir.join(f)).map(|t| t.contains("Flask(")).unwrap_or(false))?;
        port = env_value(dir, ".env", "PORT").and_then(|v| v.parse().ok()).unwrap_or(5000);
        p.args = vec!["-m".into(), "flask".into(), "--app".into(), app.trim_end_matches(".py").into(), "run".into(), "--host".into(), "0.0.0.0".into(), "--port".into(), port.to_string()];
    } else {
        r.skipped.push(Skipped { dir: dir.display().to_string(), reason: "Python project without Django/FastAPI/Flask".into() });
        return None;
    }
    p.port = Some(port);
    if venv.is_none() { p.notes.push("No virtual environment found (.venv/venv); using python from PATH.".into()); }
    Some((p, "review"))
}

fn rust(dir: &Path, dirname: &str) -> Option<Found> {
    let t = read(&dir.join("Cargo.toml"))?;
    let fw = [("actix-web", "Actix Web"), ("axum", "Axum"), ("rocket", "Rocket"), ("warp", "warp"), ("poem", "Poem")].into_iter().find(|(k, _)| t.contains(k))?.1;
    Some(simple(dir, &pretty_name(dirname, dirname), "Rust", fw, "cargo", &["run"], 8080))
}

fn java(dir: &Path, dirname: &str) -> Option<Found> {
    let build = ["pom.xml", "build.gradle", "build.gradle.kts"].iter().filter_map(|f| read(&dir.join(f))).collect::<String>();
    if !build.contains("spring-boot") { return None; }
    let maven = dir.join("pom.xml").is_file();
    let (cmd, args): (&str, Vec<&str>) = if maven {
        if dir.join("mvnw.cmd").is_file() { (".\\mvnw.cmd", vec!["spring-boot:run"]) } else { ("mvn", vec!["spring-boot:run"]) }
    } else if dir.join("gradlew.bat").is_file() { (".\\gradlew.bat", vec!["bootRun"]) } else { ("gradle", vec!["bootRun"]) };
    let mut f = simple(dir, &pretty_name(dirname, dirname), "Java", "Spring Boot", cmd, &args, 8080);
    let props = read(&dir.join("src/main/resources/application.properties")).unwrap_or_default();
    if let Some(port) = props.lines().find_map(|l| l.trim().strip_prefix("server.port=").and_then(|v| v.trim().parse().ok())) {
        f.0.port = Some(port);
        f.0.notes.retain(|n| !n.contains("framework default"));
    }
    Some(f)
}

fn first_with_ext(dir: &Path, ext: &str) -> Option<PathBuf> {
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| p.extension().and_then(|e| e.to_str()) == Some(ext))
}

fn dotnet(dir: &Path, dirname: &str, csproj: &Path) -> Option<Found> {
    if !read(csproj)?.contains("Microsoft.NET.Sdk.Web") { return None; }
    let mut f = simple(dir, &pretty_name(dirname, dirname), "C#", "ASP.NET Core", "dotnet", &["run"], 5000);
    if let Some(ls) = read(&dir.join("Properties/launchSettings.json")) {
        if let Some(i) = ls.find("http://") {
            let rest = &ls[i + 7..];
            if let Some(c) = rest.find(':') {
                if let Ok(port) = rest[c + 1..].chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse() {
                    f.0.port = Some(port);
                    f.0.notes.retain(|n| !n.contains("framework default"));
                }
            }
        }
    }
    f.0.notes.push("Set ASPNETCORE_URLS=http://0.0.0.0:<port> in the environment for LAN access.".into());
    Some(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_defaults() {
        assert_eq!(port_in_source("const PORT = process.env.PORT || 3001;"), Some(3001));
        assert_eq!(port_in_source("PORT: z.coerce.number().default(4000),"), Some(4000));
        assert_eq!(port_in_source("port: process.env.PORT ?? '5000'"), Some(5000));
        assert_eq!(port_in_source("const PORT = process.env.PORT;"), None);
    }

    #[test]
    fn compose_ports() {
        assert_eq!(compose_port("services:\n  db:\n    ports:\n      - \"5433:5432\"\n"), Some(5433));
        assert_eq!(compose_port("services:\n  api:\n    image: x\n"), None);
    }

    #[test]
    fn names() {
        assert_eq!(pretty_name("@acme/merchant-api", "x"), "Merchant Api");
    }
}
