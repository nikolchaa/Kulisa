//! The `launcher` Luau table: what the launcher's screens can do that games cannot. Running
//! `kulisa` (with its output read line by line), listing projects and templates, opening
//! folders, editors and pages, and picking a folder.

use std::cell::RefCell;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::thread;

use kulisa_cli::{Engine, Game};
use kulisa_lua::mlua::{self, Lua, Table};

/// What a running command printed, and how many of its outputs are still open.
#[derive(Default)]
struct Output {
    lines: Vec<String>,
    open: usize,
}

struct Job {
    child: Child,
    output: Arc<Mutex<Output>>,
    code: Option<i32>,
}

#[derive(Default)]
struct Jobs {
    next: u32,
    running: HashMap<u32, Job>,
}

impl Drop for Jobs {
    /// Builds and imports stop with the launcher (a restart in development, or quitting).
    fn drop(&mut self) {
        for job in self.running.values_mut() {
            if job.code.is_none() {
                stop(&mut job.child);
            }
        }
    }
}

/// Starts a program with no console window of its own (Windows) and in its own process group
/// (Unix), so it can be stopped with everything it started.
fn detached(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd
}

/// The `kulisa` program: beside the launcher (a release, or cargo's target folder), compiled
/// from the engine's source, or the one on the PATH.
pub fn kulisa() -> Command {
    let name = if cfg!(windows) { "kulisa.exe" } else { "kulisa" };
    let beside = env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join(name)));
    if let Some(exe) = beside.filter(|e| e.is_file()) {
        return Command::new(exe);
    }
    if let Ok(Engine::Source(root)) = Engine::locate() {
        let mut cargo = Command::new(env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
        cargo.arg("run").arg("-q").arg("--manifest-path").arg(root.join("Cargo.toml"));
        cargo.args(["-p", "kulisa-cli", "--bin", "kulisa", "--"]);
        return cargo;
    }
    Command::new("kulisa")
}

/// A command as a person would type it.
fn describe(cmd: &Command) -> String {
    let quote = |s: &std::ffi::OsStr| {
        let s = s.to_string_lossy();
        if s.contains(' ') { format!("\"{s}\"") } else { s.into_owned() }
    };
    std::iter::once(quote(cmd.get_program())).chain(cmd.get_args().map(quote)).collect::<Vec<_>>().join(" ")
}

/// Stops a command and everything it started (`kulisa run` starts the game).
fn stop(child: &mut Child) {
    let pid = child.id().to_string();
    #[cfg(windows)]
    let _ = detached(Command::new("taskkill").args(["/PID", &pid, "/T", "/F"])).output();
    #[cfg(unix)]
    let _ = Command::new("kill").args(["-TERM", &format!("-{pid}")]).output();
    let _ = child.kill();
}

/// Reads `from` line by line into `output` (a lone `\r` also ends a line: progress bars).
fn read_lines(from: impl Read + Send + 'static, output: Arc<Mutex<Output>>) {
    output.lock().unwrap().open += 1;
    thread::spawn(move || {
        let mut reader = BufReader::new(from);
        let mut buf = Vec::new();
        while reader.read_until(b'\n', &mut buf).is_ok_and(|n| n > 0) {
            let text = String::from_utf8_lossy(&buf);
            let mut out = output.lock().unwrap();
            for part in text.trim_end_matches(['\n', '\r']).split('\r') {
                out.lines.push(part.to_string());
            }
            buf.clear();
        }
        output.lock().unwrap().open -= 1;
    });
}

fn start(jobs: &RefCell<Jobs>, args: Vec<String>, cwd: Option<String>) -> Result<u32, String> {
    let mut cmd = kulisa();
    cmd.args(&args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.env("CARGO_TERM_COLOR", "never").env("NO_COLOR", "1");
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let mut child = detached(&mut cmd).spawn().map_err(|e| format!("could not start kulisa: {e}"))?;
    let output = Arc::new(Mutex::new(Output::default()));
    if let Some(out) = child.stdout.take() {
        read_lines(out, output.clone());
    }
    if let Some(err) = child.stderr.take() {
        read_lines(err, output.clone());
    }
    let mut jobs = jobs.borrow_mut();
    jobs.next += 1;
    let id = jobs.next;
    jobs.running.insert(id, Job { child, output, code: None });
    Ok(id)
}

/// Games in `dir` (its folders with a `main.luau`, or `dir` itself), sorted by title.
fn projects(dir: &Path) -> Vec<(PathBuf, Result<Game, String>)> {
    let mut found: Vec<_> = if dir.join("main.luau").is_file() {
        vec![dir.to_path_buf()]
    } else {
        fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.join("main.luau").is_file())
            .collect()
    };
    found.sort();
    let mut out: Vec<_> = found.into_iter().map(|p| (p.clone(), Game::open(&p))).collect();
    out.sort_by_key(|(p, g)| match g {
        Ok(g) => g.config.title.to_lowercase(),
        Err(_) => p.to_string_lossy().to_lowercase(),
    });
    out
}

/// Template names, sorted.
fn templates() -> Result<Vec<String>, String> {
    let dir = Engine::locate()?.templates();
    let mut names: Vec<String> = fs::read_dir(&dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .flatten()
        .filter(|e| e.path().join("main.luau").is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    Ok(names)
}

/// The default projects folder: `Documents/Kulisa` in the home folder.
fn home() -> PathBuf {
    let home =
        env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map_or(".".into(), PathBuf::from);
    let docs = home.join("Documents");
    if docs.is_dir() { docs.join("Kulisa") } else { home.join("Kulisa") }
}

/// Opens a folder, file or web address with what the system uses for it.
fn open(target: &str) -> Result<(), String> {
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("explorer");
        c.arg(target);
        c
    } else {
        let mut c = Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" });
        c.arg(target);
        c
    };
    // Explorer exits with 1 even when it opened the folder: only a failure to start counts.
    detached(&mut cmd).spawn().map(|_| ()).map_err(|e| format!("could not open {target}: {e}"))
}

/// Opens `path` in an editor started by `command` (`code` by default).
fn edit(path: &str, command: &str) -> Result<Child, String> {
    #[cfg(windows)]
    let mut cmd = {
        // Through cmd, which finds `code.cmd` and other batch launchers on the PATH. With `/S`
        // cmd strips only the quotes around the whole line, so a command and a path that both
        // have spaces survive. A bare name stays unquoted: a batch file started as `"code"`
        // sees the wrong folder as its own (`%~dp0`), which breaks VS Code's `code.cmd`.
        use std::os::windows::process::CommandExt;
        let program = if command.contains(' ') { format!("\"{command}\"") } else { command.to_string() };
        let mut c = Command::new("cmd");
        c.args(["/D", "/S", "/C"]).raw_arg(format!("\"{program} \"{path}\"\""));
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = Command::new(command);
        c.arg(path);
        c
    };
    detached(&mut cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("could not start `{command}`: {e}"))
}

/// Results to Luau: a value, or `nil` and the error.
fn either<T: mlua::IntoLua>(lua: &Lua, r: Result<T, String>) -> mlua::Result<mlua::MultiValue> {
    match r {
        Ok(v) => (v, mlua::Value::Nil).into_lua_multi(lua),
        Err(e) => (mlua::Value::Nil, e).into_lua_multi(lua),
    }
}

use mlua::IntoLuaMulti;

/// Adds the `launcher` table. Functions that can fail return `value` or `nil, error`.
pub fn install(lua: &Lua) -> mlua::Result<()> {
    let jobs = Rc::new(RefCell::new(Jobs::default()));
    let t = lua.create_table()?;

    t.set("home", home().to_string_lossy().into_owned())?;
    t.set("kulisa", describe(&kulisa()))?;
    t.set(
        "projects",
        lua.create_function(|lua, dir: String| {
            let list = lua.create_table()?;
            for (path, game) in projects(Path::new(&dir)) {
                let p = lua.create_table()?;
                p.set("dir", path.to_string_lossy().into_owned())?;
                p.set("folder", path.file_name().map(|n| n.to_string_lossy().into_owned()))?;
                match game {
                    Ok(g) => {
                        p.set("title", g.config.title.clone())?;
                        p.set("id", g.config.id.clone())?;
                        p.set("version", g.config.version.clone())?;
                    }
                    Err(e) => p.set("error", e)?,
                }
                list.push(p)?;
            }
            Ok(list)
        })?,
    )?;
    t.set("templates", lua.create_function(|lua, ()| either(lua, templates()))?)?;
    let j = jobs.clone();
    t.set(
        "start",
        lua.create_function(move |lua, (args, cwd): (Vec<String>, Option<String>)| {
            either(lua, start(&j, args, cwd))
        })?,
    )?;
    let j = jobs.clone();
    t.set(
        "poll",
        lua.create_function(move |lua, id: u32| {
            let r: Table = lua.create_table()?;
            let mut jobs = j.borrow_mut();
            let Some(job) = jobs.running.get_mut(&id) else {
                r.set("done", true)?;
                return Ok(r);
            };
            if job.code.is_none()
                && let Ok(Some(status)) = job.child.try_wait()
            {
                job.code = Some(status.code().unwrap_or(-1));
            }
            let (lines, open) = {
                let mut out = job.output.lock().unwrap();
                (std::mem::take(&mut out.lines), out.open)
            };
            r.set("lines", lines)?;
            if let Some(code) = job.code.filter(|_| open == 0) {
                r.set("done", true)?;
                r.set("code", code)?;
                jobs.running.remove(&id);
            }
            Ok(r)
        })?,
    )?;
    let j = jobs.clone();
    t.set(
        "stop",
        lua.create_function(move |_, id: u32| {
            if let Some(job) = j.borrow_mut().running.get_mut(&id)
                && job.code.is_none()
            {
                stop(&mut job.child);
            }
            Ok(())
        })?,
    )?;
    t.set("open", lua.create_function(|lua, target: String| either(lua, open(&target).map(|_| true)))?)?;
    t.set(
        "edit",
        lua.create_function(|lua, (path, command): (String, Option<String>)| {
            let command = command.filter(|c| !c.trim().is_empty()).unwrap_or_else(|| "code".into());
            either(lua, edit(&path, command.trim()).map(|_| true))
        })?,
    )?;
    t.set(
        "pick_folder",
        lua.create_function(|_, (title, start): (Option<String>, Option<String>)| {
            let mut dialog = rfd::FileDialog::new();
            if let Some(title) = title {
                dialog = dialog.set_title(title);
            }
            if let Some(dir) = start.map(PathBuf::from).filter(|d| d.is_dir()) {
                dialog = dialog.set_directory(dir);
            }
            Ok(dialog.pick_folder().map(|p| p.to_string_lossy().into_owned()))
        })?,
    )?;
    t.set("exists", lua.create_function(|_, path: String| Ok(Path::new(&path).exists()))?)?;
    t.set(
        "mkdir",
        lua.create_function(|lua, path: String| {
            either(lua, fs::create_dir_all(&path).map(|_| true).map_err(|e| format!("{path}: {e}")))
        })?,
    )?;
    t.set(
        "join",
        lua.create_function(|_, (a, b): (String, String)| {
            Ok(Path::new(&a).join(b).to_string_lossy().into_owned())
        })?,
    )?;
    t.set(
        "name",
        lua.create_function(|_, path: String| {
            Ok(Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()))
        })?,
    )?;
    lua.globals().set("launcher", t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("kulisa-launcher-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn finds_projects_by_title() {
        let dir = folder("projects");
        for (name, title) in [("b", "Alpha"), ("a", "Zulu")] {
            fs::create_dir_all(dir.join(name)).unwrap();
            fs::write(dir.join(name).join("main.luau"), "").unwrap();
            fs::write(dir.join(name).join("kulisa.toml"), format!("[game]\ntitle = \"{title}\"\n")).unwrap();
        }
        fs::create_dir_all(dir.join("not-a-game")).unwrap();
        let found: Vec<String> =
            projects(&dir).into_iter().map(|(_, g)| g.unwrap().config.title.clone()).collect();
        assert_eq!(found, ["Alpha", "Zulu"]);
        assert_eq!(projects(&dir.join("a")).len(), 1, "a game folder lists itself");
        assert!(projects(&dir.join("missing")).is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn runs_kulisa_and_reads_its_output() {
        // From the engine's source this runs `kulisa` beside the test or through cargo.
        let jobs = RefCell::new(Jobs::default());
        let id = start(&jobs, vec!["version".into()], None).unwrap();
        let mut lines = Vec::new();
        let code = loop {
            let mut j = jobs.borrow_mut();
            let job = j.running.get_mut(&id).unwrap();
            if job.code.is_none()
                && let Ok(Some(s)) = job.child.try_wait()
            {
                job.code = s.code();
            }
            let mut out = job.output.lock().unwrap();
            lines.append(&mut out.lines);
            if let Some(code) = job.code
                && out.open == 0
            {
                break code;
            }
            drop(out);
            drop(j);
            thread::sleep(std::time::Duration::from_millis(20));
        };
        assert_eq!(code, 0);
        assert!(lines.iter().any(|l| l.starts_with("kulisa ")), "{lines:?}");
    }

    /// `Open in editor` with an editor command and a game folder that both have spaces.
    #[cfg(windows)]
    #[test]
    fn editor_commands_keep_paths_with_spaces() {
        let dir = folder("edit");
        let tools = dir.join("my tools");
        let game = dir.join("Night Train");
        fs::create_dir_all(&tools).unwrap();
        fs::create_dir_all(&game).unwrap();
        let out = dir.join("args.txt");
        let editor = tools.join("record.cmd");
        fs::write(&editor, format!("@echo %~1> \"{}\"\r\n", out.display())).unwrap();
        let status = edit(&game.to_string_lossy(), &editor.to_string_lossy()).unwrap().wait().unwrap();
        assert!(status.success());
        let got = fs::read_to_string(&out).unwrap();
        assert_eq!(got.trim(), game.to_string_lossy());
        // A bare name on the PATH (as `code` is), run from elsewhere: the batch file must still
        // know its own folder.
        let plain = dir.join("bin");
        fs::create_dir_all(&plain).unwrap();
        fs::write(plain.join("whereami.cmd"), format!("@echo %~dp0> \"{}\"\r\n", out.display())).unwrap();
        let mut cmd = Command::new("cmd");
        {
            use std::os::windows::process::CommandExt;
            let path = format!("{};{}", plain.display(), env::var("PATH").unwrap_or_default());
            let line = format!("\"whereami \"{}\"\"", game.display());
            cmd.env("PATH", path).current_dir(&tools).args(["/D", "/S", "/C"]).raw_arg(line);
        }
        assert!(cmd.status().unwrap().success());
        let own = fs::read_to_string(&out).unwrap();
        assert_eq!(own.trim().trim_end_matches('\\'), plain.to_string_lossy(), "{own}");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn lists_the_templates() {
        assert!(templates().unwrap().contains(&"classic-vn".to_string()));
    }
}
