//! The `kulisa` command. See `kulisa help`.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use kulisa_cli::check::game_sources;
use kulisa_cli::{
    Engine, Game, Options, Profile, Result, android, check, copy_game, desktop, ios, macos, players, run,
    serve, strip_verbatim, web,
};
use kulisa_story::Diagnostics;

const HELP: &str = "kulisa: make and build Kulisa games

  kulisa new NAME [--template T] [--dir DIR]    start a game from a template (default classic-vn)
  kulisa templates                              list the templates
  kulisa import RENPY [--template T] [--dir DIR]
                                                a new game from a Ren'Py project's scripts and art
  kulisa run [GAME] [--release] [--profile P]   play it on this computer with live reload
             [--web] [--port N]                   in the browser, with live reload
             [--android] [--abi LIST]             on a connected Android device or emulator
  kulisa build TARGET [GAME] [--release] [--out DIR] [--abi LIST] [--sim] [--aab]
                                                [--universal] [--notarize]
                                                TARGET: windows, linux, macos, web, android,
                                                ios (on a Mac)
                                                --aab: an App Bundle for Google Play (android)
                                                --universal: Apple silicon and Intel (macos)
                                                --notarize: send to Apple's notary service (macos)
  kulisa check [GAME] [--json]                  find errors in the story, scripts and translations
  kulisa pack [GAME] [--out FILE]               pack the game into a .kpak
  kulisa translate CODE [GAME]                  write or update lang/CODE.txt with the game's text
  kulisa serve [DIR] [--port N]                 serve a web build

GAME is a game folder (default: the current folder). Builds go to GAME/dist/TARGET.
Released tools download each player once. A tool built from the engine's source compiles
them from where it was built, or from KULISA_ENGINE.";

/// Options that take a value.
const VALUED: &[&str] = &["--template", "--dir", "--port", "--abi", "--out", "--profile"];
const SWITCHES: &[&str] =
    &["--release", "--web", "--android", "--sim", "--aab", "--universal", "--notarize", "--json"];

struct Args {
    positional: Vec<String>,
    options: BTreeMap<String, String>,
}

impl Args {
    fn parse(args: &[String]) -> Result<Args> {
        let mut out = Args { positional: Vec::new(), options: BTreeMap::new() };
        let mut it = args.iter();
        while let Some(a) = it.next() {
            if VALUED.contains(&a.as_str()) {
                let v = it.next().ok_or(format!("{a} needs a value"))?;
                out.options.insert(a.clone(), v.clone());
            } else if SWITCHES.contains(&a.as_str()) {
                out.options.insert(a.clone(), String::new());
            } else if a.starts_with("--") {
                return Err(format!("unknown option {a}; see `kulisa help`"));
            } else {
                out.positional.push(a.clone());
            }
        }
        Ok(out)
    }

    /// Refuses more names than `command` takes, instead of leaving them out without a word.
    fn no_extra(&self, command: &str) -> Result {
        let most = match command {
            "templates" => 0,
            "new" | "import" | "run" | "check" | "pack" | "serve" => 1,
            "build" | "translate" => 2,
            _ => return Ok(()),
        };
        let Some(extra) = self.positional.get(most) else { return Ok(()) };
        Err(match command {
            "new" => {
                format!("a name with spaces needs quotes: kulisa new \"{}\"", self.positional.join(" "))
            }
            "import" => format!(
                "`kulisa import` takes one folder, but there is also `{extra}`; \
                 choose where the new game goes with --dir, and put paths with spaces in quotes"
            ),
            _ => format!("unexpected `{extra}` (paths with spaces need quotes); see `kulisa help`"),
        })
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.options.get(name).map(String::as_str)
    }

    fn has(&self, name: &str) -> bool {
        self.options.contains_key(name)
    }

    /// The game folder: positional argument `i`, or the current folder.
    fn game(&self, i: usize) -> Result<Game> {
        let dir = self.positional.get(i).map_or_else(|| PathBuf::from("."), PathBuf::from);
        let dir = fs::canonicalize(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Game::open(&strip_verbatim(dir))
    }

    fn options(&self) -> Result<Options> {
        let profile = if self.has("--release") { Profile::Release } else { Profile::Debug };
        Ok(Options { engine: Engine::locate()?, profile })
    }

    fn port(&self) -> Result<u16> {
        self.get("--port").map_or(Ok(8080), |p| p.parse().map_err(|_| format!("bad port {p}")))
    }

    fn abis(&self, default: &str) -> Vec<String> {
        self.get("--abi").unwrap_or(default).split(',').map(str::to_string).collect()
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let (command, rest) = match args.split_first() {
        Some((c, rest)) => (c.as_str(), rest),
        None => ("help", &[][..]),
    };
    let parsed = Args::parse(rest).and_then(|a| a.no_extra(command).map(|()| a));
    let result = parsed.and_then(|a| match command {
        "new" => new(&a),
        "import" => import(&a),
        "templates" => templates().map(|list| println!("{}", list.join("\n"))),
        "run" => play(&a),
        "build" => build(&a),
        "pack" => pack(&a),
        "check" => check(&a),
        "translate" => translate(&a),
        "serve" => {
            let dir = a.positional.first().map_or_else(|| PathBuf::from("dist/web"), PathBuf::from);
            serve::serve(&dir, a.port()?, None)
        }
        "help" | "--help" | "-h" => {
            println!("{HELP}");
            Ok(())
        }
        "version" | "--version" | "-V" => {
            println!("kulisa {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        other => Err(format!("unknown command `{other}`; see `kulisa help`")),
    });
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn templates() -> Result<Vec<String>> {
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

/// An id from a game name: lowercase letters, digits and `_` (`Cat Tales!` -> `cat_tales`).
fn id_from(name: &str) -> String {
    let mut id = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            id.push(c);
        } else if !id.ends_with('_') && !id.is_empty() {
            id.push('_');
        }
    }
    let id = id.trim_end_matches('_').to_string();
    if id.is_empty() { "my_game".into() } else { id }
}

/// A TOML string.
fn toml_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Sets `[game] id` and `title` in a template's `kulisa.toml` source.
fn set_identity(toml: &str, id: &str, title: &str) -> String {
    set_values(toml, "game", &[("id", toml_str(id)), ("title", toml_str(title))])
}

/// Sets keys of `[section]` (values already in TOML form) in `kulisa.toml` source, keeping
/// everything else; missing keys go at the end of the section, a missing section at the end.
fn set_values(toml: &str, section: &str, values: &[(&str, String)]) -> String {
    let header = format!("[{section}]");
    let mut done = vec![false; values.len()];
    let mut out: Vec<String> = Vec::new();
    let flush = |out: &mut Vec<String>, done: &mut [bool]| {
        for ((key, value), done) in values.iter().zip(done.iter_mut()) {
            if !*done {
                out.push(format!("{key} = {value}"));
                *done = true;
            }
        }
    };
    let (mut inside, mut seen) = (false, false);
    for line in toml.lines() {
        let t = line.trim_start();
        if t.starts_with('[') {
            if inside {
                flush(&mut out, &mut done);
            }
            inside = t.starts_with(&header);
            seen |= inside;
            out.push(line.to_string());
            continue;
        }
        let key = t.split('=').next().unwrap_or("").trim();
        match values.iter().position(|(k, _)| *k == key).filter(|_| inside && t.contains('=')) {
            Some(i) => {
                out.push(format!("{key} = {}", values[i].1));
                done[i] = true;
            }
            None => out.push(line.to_string()),
        }
    }
    if !seen {
        out.extend([String::new(), header]);
    }
    if inside || !seen {
        flush(&mut out, &mut done);
    }
    out.join("\n") + "\n"
}

/// Copies `template` to `dest` (which must be new or empty) and names the game `title`.
fn create_game(template: &str, dest: &Path, title: &str) -> Result {
    let available = templates()?;
    if !available.iter().any(|t| t == template) {
        return Err(format!("no template `{template}`; templates: {}", available.join(", ")));
    }
    if dest.exists() && fs::read_dir(dest).map(|mut d| d.next().is_some()).unwrap_or(true) {
        return Err(format!("{} already exists and is not empty", dest.display()));
    }
    copy_game(&Engine::locate()?.templates().join(template), dest)?;
    edit_config(dest, |toml| set_identity(toml, &id_from(title), title))
}

fn edit_config(game: &Path, f: impl FnOnce(&str) -> String) -> Result {
    let path = game.join(kulisa_platform::CONFIG_FILE);
    let toml = fs::read_to_string(&path).unwrap_or_default();
    fs::write(&path, f(&toml)).map_err(|e| format!("{}: {e}", path.display()))
}

/// The command that goes to `dir`, ready to paste: quoted when its name needs that.
fn cd(dir: &Path) -> String {
    let dir = dir.display().to_string();
    let plain = |c: char| c.is_alphanumeric() || "-_./\\:".contains(c);
    if dir.chars().all(plain) { format!("cd {dir}") } else { format!("cd \"{dir}\"") }
}

fn new(a: &Args) -> Result {
    let name = a.positional.first().ok_or("kulisa new NAME [--template T]")?;
    let template = a.get("--template").unwrap_or("classic-vn");
    let dest = a.get("--dir").map_or_else(|| PathBuf::from(name), PathBuf::from);
    create_game(template, &dest, name)?;
    println!("Created {} from the {template} template.", dest.display());
    println!("Play it with live reload:\n  {}\n  kulisa run", cd(&dest));
    Ok(())
}

/// `.kulisa` files under `dir`, as (path relative to the game, source).
fn stories(game: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut stack = vec![game.join("story")];
    while let Some(dir) = stack.pop() {
        for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "kulisa")
                && let (Ok(src), Ok(rel)) = (fs::read_to_string(&p), p.strip_prefix(game))
            {
                out.push((rel.to_string_lossy().replace('\\', "/"), src));
            }
        }
    }
    out.sort();
    out
}

fn import(a: &Args) -> Result {
    let src = a.positional.first().ok_or("kulisa import RENPY_PROJECT [--template T] [--dir DIR]")?;
    let src = strip_verbatim(fs::canonicalize(src).map_err(|e| format!("{src}: {e}"))?);
    let mut imported = kulisa_renpy::import(&src)?;
    let project =
        if src.file_name().is_some_and(|n| n == "game") { src.parent().unwrap_or(&src) } else { &src };
    let folder = project.file_name().map_or("renpy-game".into(), |n| n.to_string_lossy().into_owned());
    let title = imported.info.title.clone().unwrap_or_else(|| folder.clone());
    let template = a.get("--template").unwrap_or("classic-vn");
    let dest = a.get("--dir").map_or_else(|| PathBuf::from(format!("{folder}-kulisa")), PathBuf::from);
    create_game(template, &dest, &title)?;

    // The template's sample story goes; the Ren'Py one takes its place.
    for (path, _) in stories(&dest) {
        fs::remove_file(dest.join(&path)).map_err(|e| format!("{path}: {e}"))?;
    }
    // So do its sample images, except those its own Luau shows by path (a title screen's art);
    // the main menu shows the game's own art, or black.
    remove_sample_images(&dest)?;
    let menu = match &imported.menu_background {
        Some(name) => {
            let words: Vec<String> = name.split_whitespace().map(|w| format!("{w:?}")).collect();
            format!("{{ {} }}", words.join(", "))
        }
        None => "{ \"black\" }".into(),
    };
    let config = dest.join("game/config.luau");
    let mut settings = "";
    if let Ok(src) = fs::read_to_string(&config) {
        let edited: Vec<String> = src
            .lines()
            .map(|l| {
                if l.starts_with("config.menu_background =") {
                    format!("config.menu_background = {menu}")
                } else if l == "config.looks = {}" && !imported.looks.is_empty() {
                    // The imported layered images' looks (from Ren'Py's attribute lists).
                    format!("{l}\n{}", imported.looks.join("\n"))
                } else if l == "config.side_images = {}" && !imported.side_images.is_empty() {
                    format!("{l}\n{}", imported.side_images.join("\n"))
                } else if l == "return config" {
                    // The game's places, colors, pictures and transitions, where the template has some.
                    let has = |table: &str| src.contains(&format!("\nconfig.{table} ="));
                    let of_game: Vec<&str> = imported
                        .config
                        .iter()
                        .filter(|(table, _)| has(table))
                        .map(|(_, lines)| lines.as_str())
                        .collect();
                    if of_game.is_empty() {
                        l.to_string()
                    } else {
                        settings = "- Transitions, places, animated images and plain colors are at the end of \
                                    `game/config.luau`. Transitions that Kulisa has nothing for, such as ones \
                                    made in Python, play as a dissolve, which is noted below.\n";
                        format!(
                            "-- From the Ren'Py game --------------------------\n\n{}\n\n{l}",
                            of_game.join("\n")
                        )
                    }
                } else {
                    l.to_string()
                }
            })
            .collect();
        fs::write(&config, edited.join("\n") + "\n").map_err(|e| format!("{}: {e}", config.display()))?;
    }
    // The game's look (text box, names, choices, quick menu), after the theme table.
    let theme = dest.join("game/theme.luau");
    if !imported.theme.is_empty() {
        let src = fs::read_to_string(&theme).unwrap_or_default();
        let mut placed = false;
        let mut edited: Vec<String> = Vec::new();
        for l in src.lines() {
            edited.push(l.to_string());
            if !placed && l.trim_end() == "local theme = {}" {
                edited.push(String::new());
                edited.extend(imported.theme.iter().cloned());
                placed = true;
            }
        }
        if placed {
            fs::write(&theme, edited.join("\n") + "\n").map_err(|e| format!("{}: {e}", theme.display()))?;
        } else {
            eprintln!(
                "The template has no game/theme.luau with `local theme = {{}}`: the game's look was not kept."
            );
        }
    }
    for (path, source) in &imported.stories {
        let p = dest.join(path);
        fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::write(&p, source).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    let mut copied = 0;
    let mut missing = Vec::new();
    for (from, to) in &imported.copies {
        let p = dest.join(to);
        fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
        match fs::copy(from, &p) {
            Ok(_) => copied += 1,
            Err(e) => missing.push(format!("{}: {e}", from.display())),
        }
    }
    let info = &imported.info;
    edit_config(&dest, |toml| {
        let mut toml = toml.to_string();
        if let Some(v) = &info.version {
            toml = set_values(&toml, "game", &[("version", toml_str(v))]);
        }
        if let Some((w, h)) = info.size {
            toml = set_values(&toml, "display", &[("width", w.to_string()), ("height", h.to_string())]);
        }
        toml
    })?;

    // The game's own main menu, in a template that has a menu to replace.
    let replaces =
        ["ui/main_menu.luau", "game/actions.luau", "game/config.luau"].iter().all(|f| dest.join(f).is_file());
    if replaces {
        imported.use_main_menu();
    }
    let menu = match &imported.main_menu {
        Some(menu) if replaces => {
            for (from, to) in &menu.copies {
                let p = dest.join(to);
                fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
                match fs::copy(from, &p) {
                    Ok(_) => copied += 1,
                    Err(e) => missing.push(format!("{}: {e}", from.display())),
                }
            }
            fs::write(dest.join("ui/main_menu.luau"), &menu.luau).map_err(|e| e.to_string())?;
            "- The main menu is the game's own, as `ui/main_menu.luau`; its files are in `menu/`.\n"
        }
        Some(_) => "- The game's main menu was not brought over: this template has none to replace.\n",
        None => "",
    };

    // A converted line that is not valid Luau would otherwise only show when the game starts.
    let errors = check::check(&dest).errors;
    let compiled = if errors.is_empty() { Ok(()) } else { Err(Diagnostics(errors).to_string()) };
    let report = import_report(&src, &imported, copied, &missing, &compiled, &[settings, menu]);
    fs::write(dest.join("IMPORT.md"), report).map_err(|e| e.to_string())?;

    println!(
        "Imported {} into {}: {} story files, {copied} files copied, {} notes (see IMPORT.md).",
        src.display(),
        dest.display(),
        imported.stories.len(),
        imported.notes.len()
    );
    match compiled {
        Ok(()) => println!("The story compiles. Play it with:\n  {}\n  kulisa run", cd(&dest)),
        Err(e) => println!("The game has errors (also in IMPORT.md):\n{e}"),
    }
    Ok(())
}

/// Deletes the files under the game's `images/` that no `.luau` code of the game names by path
/// (comments, which name sample files to explain things, do not count).
fn remove_sample_images(game: &Path) -> Result {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() { walk(&p, out) } else { out.push(p) }
        }
    }
    let mut files = Vec::new();
    walk(game, &mut files);
    let luau: String = files
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "luau"))
        .filter_map(|p| fs::read_to_string(p).ok())
        .flat_map(|src| {
            src.lines().map(|l| format!("{}\n", l.split("--").next().unwrap_or(""))).collect::<Vec<_>>()
        })
        .collect();
    for p in files.iter().filter(|p| p.starts_with(game.join("images"))) {
        let rel = p.strip_prefix(game).unwrap_or(p).to_string_lossy().replace('\\', "/");
        if !luau.contains(&rel) {
            fs::remove_file(p).map_err(|e| format!("{rel}: {e}"))?;
        }
    }
    Ok(())
}

fn import_report(
    src: &Path,
    imported: &kulisa_renpy::Import,
    copied: usize,
    missing: &[String],
    compiled: &std::result::Result<(), String>,
    of_template: &[&str],
) -> String {
    let mut r = format!(
        "# Imported from Ren'Py\n\nFrom `{}`: {} story files in `story/`, {copied} images and sounds copied.\n\n",
        src.display(),
        imported.stories.len()
    );
    r.push_str(match compiled {
        Ok(()) => "The story compiles.\n\n",
        Err(_) => "**The game has errors:**\n\n",
    });
    if let Err(e) = compiled {
        r.push_str(&format!("```\n{e}\n```\n\n"));
    }
    r.push_str(
        "## What to check\n\n\
         - Lines the import could not convert are in the story as `# Ren'Py:` comments.\n\
         - Screens, styles and Python code are Ren'Py's own; Kulisa games do them in Luau \
         (see `ui/` and `game/` in this template, and https://nikolchaa.github.io/Kulisa/api/).\n\
         - Animations are steps under `show` and `scene` now, and the game's `transform`s are in \
         `story/movement.kulisa` (https://nikolchaa.github.io/Kulisa/story/movement/).\n\
         - Layered images are folders in `images/`; `config.looks` in `game/config.luau` can give an \
         attribute several layers, as an `attribute_function` did.\n\
         - The main menu shows the game's `gui.main_menu_background` (or black): `config.menu_background` \
         in `game/config.luau`.\n",
    );
    r.push_str(&of_template.concat());
    r.push('\n');
    if !missing.is_empty() {
        r.push_str("## Files that could not be copied\n\n");
        for m in missing {
            r.push_str(&format!("- {m}\n"));
        }
        r.push('\n');
    }
    if !imported.notes.is_empty() {
        r.push_str("## Notes\n");
        let mut file = None;
        for n in &imported.notes {
            if file != Some(&n.file) {
                r.push_str(&format!("\n### {}\n\n", n.file));
                file = Some(&n.file);
            }
            match n.line {
                0 => r.push_str(&format!("- {}\n", n.message)),
                l => r.push_str(&format!("- line {l}: {}\n", n.message)),
            }
        }
    }
    r
}

fn play(a: &Args) -> Result {
    let game = a.game(0)?;
    let opts = a.options()?;
    if a.has("--web") {
        let out = game.dir.join("dist/web-dev");
        web::build(&game, &opts, &out)?;
        return serve::serve(&out, a.port()?, Some(&game.dir));
    }
    if a.has("--android") {
        let apk = game.dir.join("dist/android").join(format!("{}.apk", game.config.id));
        let abis = a.abis("arm64-v8a,x86_64");
        let abis: Vec<&str> = abis.iter().map(String::as_str).collect();
        android::build(&game, &opts, &abis, &apk)?;
        return android::install_and_start(&game, &apk);
    }
    if cfg!(all(unix, not(target_os = "macos"))) {
        kulisa_cli::convert_videos(&game)?;
    }
    let mut player = match &opts.engine {
        Engine::Source(root) => {
            let mut cargo = Command::new(env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
            cargo.current_dir(root).args(["run", "-p", "kulisa-player"]);
            if opts.profile == Profile::Release {
                cargo.arg("--release");
            }
            cargo.arg("--");
            cargo
        }
        Engine::Released(tool) => {
            let host = desktop::host();
            Command::new(players::released(tool, host)?.join(players::files(host)[0]))
        }
    };
    player.arg("--dev").arg(&game.dir);
    if let Some(p) = a.get("--profile") {
        player.env("KULISA_PROFILE", p);
    }
    if let Some(lib) = desktop::steam_library(&game, desktop::host())? {
        player.env("KULISA_STEAM_API", lib);
    }
    run(&mut player)
}

fn build(a: &Args) -> Result {
    let target = a.positional.first().ok_or("kulisa build TARGET [GAME]; see `kulisa help`")?.as_str();
    let game = checked(a.game(1)?)?;
    let opts = a.options()?;
    let out = a.get("--out").map_or_else(|| game.dir.join("dist").join(target), PathBuf::from);
    match target {
        "macos" => {
            let package = macos::Package { universal: a.has("--universal"), notarize: a.has("--notarize") };
            macos::build(&game, &opts, package, &out).map(|_| ())
        }
        "windows" | "linux" => desktop::build(&game, &opts, target, &out).map(|_| ()),
        "web" => web::build(&game, &opts, &out),
        "android" => {
            let abis = a.abis("arm64-v8a");
            let abis: Vec<&str> = abis.iter().map(String::as_str).collect();
            if a.has("--aab") {
                android::bundle(&game, &opts, &abis, &out.join(format!("{}.aab", game.config.id)))
            } else {
                android::build(&game, &opts, &abis, &out.join(format!("{}.apk", game.config.id)))
            }
        }
        "ios" if cfg!(target_os = "macos") => {
            ios::build(&game, &opts, a.has("--sim"), &out.join(format!("{}.app", game.file_name())))
        }
        "ios" => Err("iOS builds need a Mac with Xcode".into()),
        other => Err(format!("unknown target `{other}`: windows, linux, macos, web, android or ios")),
    }
}

/// Prints every error in the game's stories, language files and Luau; fails when there are any.
fn check(a: &Args) -> Result {
    let game = a.game(0)?;
    let report = check::check(&game.dir);
    let n = report.errors.len();
    let count = error_count(n);
    if a.has("--json") {
        println!("{}", report.to_json());
    } else {
        if n > 0 {
            println!("{}\n", Diagnostics(report.errors));
        }
        println!("{} story files, {} language files, {count}.", report.stories, report.languages);
    }
    if n > 0 { Err(format!("{count} in {}", game.dir.display())) } else { Ok(()) }
}

fn error_count(n: usize) -> String {
    match n {
        0 => "no errors".to_string(),
        1 => "1 error".to_string(),
        n => format!("{n} errors"),
    }
}

/// The game to build or pack, which must have no errors: it would start with its error view.
fn checked(game: Game) -> Result<Game> {
    let errors = check::check(&game.dir).errors;
    if errors.is_empty() {
        return Ok(game);
    }
    let n = error_count(errors.len());
    Err(format!("{n} in {}, so nothing was built\n\n{}", game.dir.display(), Diagnostics(errors)))
}

fn translate(a: &Args) -> Result {
    let code = a.positional.first().ok_or("kulisa translate CODE [GAME]; CODE is like ja or pt-BR")?;
    if !kulisa_story::valid_lang_code(code) {
        return Err(format!("`{code}` cannot name a language; use a code like ja or pt-BR"));
    }
    let game = a.game(1)?;
    let title = kulisa_story::LangSource {
        who: None,
        text: game.config.title.clone(),
        place: kulisa_platform::CONFIG_FILE.to_string(),
    };
    let mut sources = vec![title];
    for (path, src) in game_sources(&game.dir, "kulisa").map_err(|e| e.to_string())? {
        let file = kulisa_story::parse(&path, &src).map_err(|e| Diagnostics(e).to_string())?;
        sources.extend(kulisa_story::story_strings(&file));
    }
    for (path, src) in game_sources(&game.dir, "luau").map_err(|e| e.to_string())? {
        sources.extend(kulisa_story::script_strings(&path, &src));
    }
    let path = game.dir.join("lang").join(format!("{code}.txt"));
    let name = format!("lang/{code}.txt");
    // A file that cannot be read is an error, never a missing one: it is written over below.
    let assets = kulisa_platform::Assets::dir(&game.dir);
    let old = match assets.exists(&name) {
        true => {
            let src = assets.read_string(&name)?;
            Some(kulisa_story::parse_language(&name, &src).map_err(|e| e.to_string())?)
        }
        false => None,
    };
    let (text, report) = kulisa_story::update_language(code, old.as_ref(), &sources);
    fs::create_dir_all(game.dir.join("lang")).map_err(|e| e.to_string())?;
    fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    println!(
        "{name}: {} texts, {} to translate, {} no longer used.",
        report.total, report.missing, report.unused
    );
    Ok(())
}

fn pack(a: &Args) -> Result {
    let game = checked(a.game(0)?)?;
    let out = a
        .get("--out")
        .map_or_else(|| game.dir.join("dist").join(format!("{}.kpak", game.config.id)), PathBuf::from);
    if let Some(dir) = out.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    fs::write(&out, game.pack()?).map_err(|e| format!("{}: {e}", out.display()))?;
    eprintln!("wrote {}", out.display());
    if !kulisa_platform::game_videos(&game.dir)?.is_empty() {
        eprintln!("videos stay out of the pack: keep them beside it, at the same paths as in the game");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_from_names() {
        assert_eq!(id_from("Cat Tales!"), "cat_tales");
        assert_eq!(id_from("  My  Game 2 "), "my_game_2");
        assert_eq!(id_from("???"), "my_game");
    }

    #[test]
    fn sets_the_identity() {
        let toml =
            "# hi\n[game]\nid = \"old\"\ntitle = \"Old\"\nversion = \"1.0.0\"\n\n[display]\nwidth = 1\n";
        let out = set_identity(toml, "cats", "Cats \"Two\"");
        assert_eq!(
            out,
            "# hi\n[game]\nid = \"cats\"\ntitle = \"Cats \\\"Two\\\"\"\nversion = \"1.0.0\"\n\n[display]\nwidth = 1\n"
        );
        let parsed = kulisa_platform::GameConfig::parse(Some(&out)).unwrap();
        assert_eq!((parsed.id.as_str(), parsed.title.as_str()), ("cats", "Cats \"Two\""));
        let out = set_identity("[display]\nwidth = 1\n", "cats", "Cats");
        assert!(out.ends_with("[game]\nid = \"cats\"\ntitle = \"Cats\"\n"), "{out}");
        let out = set_identity("[game]\nversion = \"2\"\n[display]\n", "cats", "Cats");
        assert_eq!(out, "[game]\nversion = \"2\"\nid = \"cats\"\ntitle = \"Cats\"\n[display]\n");
    }

    #[test]
    fn sets_values_in_sections() {
        let toml =
            "[game]\nid = \"a\"\n\n[display]\nwidth = 1920\nheight = 1080\n\n[display.phone]\nwidth = 1080\n";
        let out = set_values(toml, "display", &[("width", "1280".into()), ("height", "720".into())]);
        assert_eq!(
            out,
            "[game]\nid = \"a\"\n\n[display]\nwidth = 1280\nheight = 720\n\n[display.phone]\nwidth = 1080\n"
        );
        let out = set_values("[game]\nid = \"a\"\n", "display", &[("width", "1280".into())]);
        assert_eq!(out, "[game]\nid = \"a\"\n\n[display]\nwidth = 1280\n");
    }

    /// A game folder with `story`, and arguments that name it after `first`.
    fn game(name: &str, story: &str, first: &str) -> (PathBuf, Args) {
        let dir = env::temp_dir().join(format!("kulisa-main-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("lang")).unwrap();
        fs::write(dir.join("main.luau"), "").unwrap();
        fs::write(dir.join("s.kulisa"), story).unwrap();
        let args = [first.to_string(), dir.to_string_lossy().into()];
        (dir, Args::parse(&args).unwrap())
    }

    #[test]
    fn an_import_brings_places_and_transitions() {
        let dir = env::temp_dir().join(format!("kulisa-main-import-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("lake/game")).unwrap();
        fs::write(
            dir.join("lake/game/script.rpy"),
            "image sky = Solid(\"#8cf\")\n\
             define flash = Fade(0.1, 0.0, 0.4, color=\"#fff\")\n\
             transform peek:\n    xpos 0.3\n\
             label start:\n    scene sky with flash\n    show mila at peek\n    \"Hi.\"\n    return\n",
        )
        .unwrap();
        for (template, shows_them) in [("classic-vn", true), ("text-rpg", false)] {
            let (src, dest) = (dir.join("lake"), dir.join(template));
            let args = [&src, Path::new("--template"), Path::new(template), Path::new("--dir"), &dest];
            import(&Args::parse(&args.map(|a| a.to_string_lossy().into_owned())).unwrap()).unwrap();
            let config = fs::read_to_string(dest.join("game/config.luau")).unwrap();
            let flash =
                "    flash = { shader = \"shaders/fade.wgsl\", time = 0.5, params = { 1, 1, 1, 0.2, 0 } },\n";
            assert_eq!(config.contains(flash), shows_them, "{config}");
            assert_eq!(config.contains("\nconfig.solids.sky = \"#8cf\"\n"), shows_them, "{config}");
            assert!(config.ends_with("\nreturn config\n"), "{config}");
            let report = fs::read_to_string(dest.join("IMPORT.md")).unwrap();
            assert_eq!(report.contains("Transitions, places, "), shows_them, "{report}");
            assert!(report.contains("The story compiles."), "{report}");
            let movement = fs::read_to_string(dest.join("story/movement.kulisa")).unwrap();
            assert!(movement.contains("transform peek:\n    pos_x 0.3"), "{movement}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_game_with_errors_is_not_built() {
        let (dir, args) = game("build", "label start:\n    $ gold = 1 +\n", "windows");
        let err = build(&args).unwrap_err();
        assert!(err.starts_with("1 error in ") && err.contains("s.kulisa:2:7: error: Luau:"), "{err}");
        assert!(!dir.join("dist").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn translating_never_writes_over_a_file_it_cannot_read() {
        let (dir, args) = game("lang", "label start:\n    \"Hello.\"\n", "fr");
        let file = dir.join("lang/fr.txt");
        let latin1 = b"Hello.\n= Caf\xe9\n";
        fs::write(&file, latin1).unwrap();
        assert!(translate(&args).unwrap_err().contains("not UTF-8 text"));
        assert_eq!(fs::read(&file).unwrap(), latin1);
        fs::write(&file, "Hello.\n= Café\n").unwrap();
        translate(&args).unwrap();
        assert!(fs::read_to_string(&file).unwrap().contains("= Café"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn extra_names_are_refused() {
        let check = |command: &str, args: &[&str]| {
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            Args::parse(&args).unwrap().no_extra(command)
        };
        assert!(check("new", &["My First Game", "--dir", "first"]).is_ok());
        let err = check("new", &["My", "First", "Game"]).unwrap_err();
        assert!(err.ends_with("kulisa new \"My First Game\""), "{err}");
        assert!(check("import", &["cats", "--dir", "cats-kulisa"]).is_ok());
        let err = check("import", &["cats", "cats-kulisa"]).unwrap_err();
        assert!(err.contains("`cats-kulisa`") && err.contains("--dir"), "{err}");
        assert!(check("build", &["web", "cats"]).is_ok() && check("run", &[]).is_ok());
        assert!(check("build", &["web", "my", "cats"]).unwrap_err().contains("`cats`"));
    }

    #[test]
    fn printed_folders_can_be_pasted() {
        assert_eq!(cd(Path::new("cat-tales")), "cd cat-tales");
        assert_eq!(cd(Path::new("C:\\games\\cat_tales.v2")), "cd C:\\games\\cat_tales.v2");
        assert_eq!(cd(Path::new("My First Game")), "cd \"My First Game\"");
        assert_eq!(cd(Path::new("Kitty's & Co")), "cd \"Kitty's & Co\"");
    }

    #[test]
    fn parses_arguments() {
        let args: Vec<String> = ["web", "games/cats", "--release", "--out", "x"].map(String::from).to_vec();
        let a = Args::parse(&args).unwrap();
        assert_eq!(a.positional, ["web", "games/cats"]);
        assert!(a.has("--release") && a.get("--out") == Some("x"));
        assert!(Args::parse(&["--relase".to_string()]).is_err());
        assert!(Args::parse(&["--out".to_string()]).is_err());
    }
}
