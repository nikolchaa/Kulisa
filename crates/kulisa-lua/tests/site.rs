//! Plays the examples on the website's Luau API pages, one test for each page. A code block titled
//! `main.luau` is a whole game, so each must start, run and take input without errors. Blocks with
//! another file name are files the examples after them on that page use; scripts and stories
//! (`lib/`, `story/`) are there on the other pages too. The games start from
//! `templates/classic-vn`, as the pages tell readers to. With `KULISA_SHOTS=<dir>` the tests save
//! two screenshots of each.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use kulisa_core::Vec2;
use kulisa_lua::Game;
use kulisa_platform::Assets;
use kulisa_render::Renderer;

macro_rules! pages {
    ($($page:ident)*) => {
        const PAGES: &[&str] = &[$(stringify!($page)),*];
        $(#[test]
        fn $page() {
            play(&stringify!($page).replace('_', "-"));
        })*
    };
}

pages! {
    index settings display nodes animation input interaction screens widgets sound
    story saves languages files shaders particles meshes motion steam live_reload
}

#[test]
fn every_page_has_a_test() {
    let mut pages: Vec<String> = std::fs::read_dir(root().join("site/src/content/docs/api"))
        .unwrap()
        .map(|e| e.unwrap().path().file_stem().unwrap().to_string_lossy().replace('-', "_"))
        .collect();
    pages.sort();
    let mut tests = PAGES.to_vec();
    tests.sort();
    assert_eq!(tests, pages, "the list in `pages!` and the pages differ");
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

const WINDOW: (u32, u32) = (640, 360);

struct Block {
    /// The line of the page its code starts on.
    line: usize,
    file: String,
    code: String,
}

/// The code blocks of a page that name a file: ```` ```luau title="main.luau" ````.
fn blocks(page: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut lines = page.lines().zip(1..);
    while let Some((fence, line)) = lines.next() {
        if !fence.starts_with("```") {
            continue;
        }
        let code: Vec<&str> = lines.by_ref().map(|(l, _)| l).take_while(|l| *l != "```").collect();
        if let Some(file) = fence.split("title=\"").nth(1).and_then(|t| t.split('"').next()) {
            out.push(Block { line: line + 1, file: file.to_string(), code: code.join("\n") });
        }
    }
    out
}

fn write(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn copy_folder(from: &Path, to: &Path) {
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_folder(&path, &target)
        } else {
            write(&target, &std::fs::read(path).unwrap())
        }
    }
}

fn wait(g: &mut Game, secs: f32) {
    for _ in 0..(secs * 30.0) as usize {
        g.frame(1.0 / 30.0);
    }
}

/// What a curious player does: drags across the window, clicks around, types and picks up a gamepad.
fn poke(g: &mut Game) {
    let at = |x: f32, y: f32| Some(Vec2::new(x * WINDOW.0 as f32, y * WINDOW.1 as f32));
    for y in [0.35, 0.55, 0.85] {
        g.pointer_moved(at(0.22, y));
        g.pressed("left");
        for x in [0.3, 0.5, 0.78] {
            g.pointer_moved(at(x, y));
            wait(g, 0.1);
        }
        g.released("left");
        for x in [0.22, 0.5, 0.78] {
            g.pointer_moved(at(x, y));
            g.pressed("left");
            g.released("left");
            wait(g, 0.1);
        }
    }
    g.wheel(1.0);
    for key in ["space", "1", "left", "enter", "a", "f5", "f9", "escape"] {
        g.key(key, true);
        g.key(key, false);
        g.text_input("Mila");
        wait(g, 0.1);
    }
    g.gamepad_connected(0, Some("Pad"));
    g.gamepad_button(0, "a", true);
    g.gamepad_button(0, "a", false);
    g.gamepad_axis(0, "lx", 0.8);
}

/// Draws the game, which must not have raised an error by now.
fn look(g: &mut Game, example: &str, shot: &str) {
    g.render();
    let errors = g.shown_errors();
    assert!(errors.is_empty(), "{example}: {}", errors.join("\n"));
    let Some(dir) = std::env::var_os("KULISA_SHOTS") else { return };
    if let Some(img) = g.renderer().read_pixels() {
        write(&Path::new(&dir).join(format!("{shot}.png")), &img.encode_png().unwrap());
    }
}

/// How many tests use the folder below right now.
static TESTS: Mutex<usize> = Mutex::new(0);

/// The folder with the games of all pages and their saves, which stay out of a developer's own.
/// It is there while a test runs.
struct Temp(PathBuf);

impl Temp {
    fn new() -> Temp {
        let mut tests = TESTS.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("kulisa-site-test-{}", std::process::id()));
        if *tests == 0 {
            // SAFETY: no game runs, and the other tests wait for the lock before they start one.
            unsafe { std::env::set_var("KULISA_DATA_DIR", dir.join("data")) };
        }
        *tests += 1;
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let mut tests = TESTS.lock().unwrap();
        *tests -= 1;
        if *tests == 0 {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn play(page: &str) {
    let temp = Temp::new();
    let root = root();
    let read = |page: &str| {
        let path = root.join(format!("site/src/content/docs/api/{page}.mdx"));
        blocks(&std::fs::read_to_string(path).unwrap())
    };
    let dir = temp.0.join(page);
    copy_folder(&root.join("templates/classic-vn"), &dir);
    // Pages are played at the same time, so each gets an id, and with it saves, of its own.
    let toml = std::fs::read_to_string(dir.join("kulisa.toml")).unwrap();
    assert!(toml.contains("\"kulisa_classic_vn\""), "the template has another id now");
    write(&dir.join("kulisa.toml"), toml.replace("kulisa_classic_vn", page).as_bytes());
    // The template has no sounds or videos; the pages ask readers for their own.
    let door = root.join("templates/desktop-os/audio/pop.wav");
    write(&dir.join("audio/door.wav"), &std::fs::read(door).unwrap());
    for ext in ["mp4", "ivf", "ogg"] {
        let clip = root.join(format!("crates/kulisa-video/tests/data/clip.{ext}"));
        write(&dir.join(format!("movies/intro.{ext}")), &std::fs::read(clip).unwrap());
    }
    for name in PAGES {
        for block in read(&name.replace('_', "-")) {
            if block.file.starts_with("lib/") || block.file.starts_with("story/") {
                write(&dir.join(&block.file), block.code.as_bytes());
            }
        }
    }

    for block in read(page) {
        write(&dir.join(&block.file), block.code.as_bytes());
        if block.file != "main.luau" {
            continue;
        }
        let example = format!("the example at {page}.mdx:{}", block.line);
        let renderer = match pollster::block_on(Renderer::headless(WINDOW.0, WINDOW.1)) {
            Ok(r) => r,
            Err(e) if std::env::var_os("KULISA_REQUIRE_GPU").is_some() => panic!("no GPU adapter: {e}"),
            Err(e) => return eprintln!("skipping: {e}"),
        };
        let mut g = Game::new(Assets::dir(&dir), renderer)
            .unwrap_or_else(|e| panic!("{example} does not start: {e}"));
        wait(&mut g, 1.5);
        look(&mut g, &example, &format!("{page}-{}-a", block.line));
        poke(&mut g);
        wait(&mut g, 1.5);
        look(&mut g, &example, &format!("{page}-{}-b", block.line));
    }
}
