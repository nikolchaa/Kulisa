//! A main menu `kulisa import` converted, run in `templates/classic-vn` headless: the Luau
//! must load, stand where Ren'Py had it, and its buttons must call the template's actions.

use std::path::{Path, PathBuf};

use kulisa_core::Vec2;
use kulisa_lua::Game;
use kulisa_platform::Assets;
use kulisa_render::Renderer;

const TEMPLATE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../templates/classic-vn");

/// Every kind of widget the import writes: a row of buttons, an image button, an image, a
/// framed column with text, a colored box and a spacer.
const SCREENS: &str = r##"
screen main_menu():
    add Solid("#10203040")
    add "art/plate.png" xpos 20 ypos 20
    hbox:
        xalign 0.5
        yalign 0.9
        spacing 10
        textbutton "Begin" action Start() xsize 200 ysize 100 background "art/plate.png"
        textbutton "Pick up" action ShowMenu("load") xsize 200 ysize 100:
            hover_background Frame("art/plate.png", 8, 8)
            text_font "fonts/hand.ttf"
            text_size 30
            text_bold True
        null width 40
        textbutton "{i}Options{/i}" action ShowMenu("preferences") xsize 200 ysize 100
        if renpy.variant("pc"):
            textbutton "Leave" action Quit() xsize 200 ysize 100
    imagebutton:
        idle "art/plate.png"
        hover "art/plate.png"
        xalign 1.0
        action ShowMenu("load")
    frame:
        pos (400, 40)
        xsize 300
        background "#0008"
        has vbox xalign 0.5
        text "{b}[config.name!t]{/b} [config.version]" xalign 0.5
"##;

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let (p, dest) = (e.path(), to.join(e.file_name()));
        if p.is_dir() {
            copy_dir(&p, &dest);
        } else {
            std::fs::copy(&p, &dest).unwrap();
        }
    }
}

fn write(path: PathBuf, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// A Ren'Py project and the template with its main menu, as `kulisa import` puts them
/// together.
fn imported_game(root: &Path) -> PathBuf {
    let renpy = root.join("renpy/game");
    let template = Path::new(TEMPLATE);
    write(renpy.join("script.rpy"), b"label start:\n    \"Hello.\"\n    return\n");
    write(renpy.join("gui.rpy"), b"init python:\n    gui.init(1280, 720)\n");
    write(renpy.join("screens.rpy"), SCREENS.as_bytes());
    write(renpy.join("art/plate.png"), &std::fs::read(template.join("gui/round.png")).unwrap());
    write(renpy.join("fonts/hand.ttf"), &std::fs::read(template.join("fonts/Inter-Bold.ttf")).unwrap());
    let imported = kulisa_renpy::import(&root.join("renpy")).unwrap();
    let menu = imported.main_menu.expect("a converted menu");

    let game = root.join("game");
    copy_dir(template, &game);
    std::fs::remove_file(game.join("story/script.kulisa")).unwrap();
    for (path, source) in &imported.stories {
        write(game.join(path), source.as_bytes());
    }
    for (from, to) in &menu.copies {
        write(game.join(to), &std::fs::read(from).unwrap());
    }
    write(game.join("ui/main_menu.luau"), menu.luau.as_bytes());
    let toml = std::fs::read_to_string(game.join("kulisa.toml")).unwrap();
    let toml = toml.replace("width = 1920", "width = 1280").replace("height = 1080", "height = 720");
    write(game.join("kulisa.toml"), toml.as_bytes());
    game
}

fn frames(g: &mut Game, n: usize) {
    for _ in 0..n {
        g.frame(0.05);
    }
}

fn eval(g: &Game, src: &str) -> String {
    g.eval("t", &format!("return tostring({src})")).unwrap_or_else(|e| panic!("{src}: {e}"))
}

fn click(g: &mut Game, x: f32, y: f32) {
    g.pointer_moved(Some(Vec2::new(x, y)));
    frames(g, 2);
    g.pressed("left");
    g.released("left");
    frames(g, 5);
}

#[test]
fn a_converted_menu_runs() {
    let root = std::env::temp_dir().join(format!("kulisa-renpy-menu-run-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    // SAFETY: this binary has one test, so no other thread reads the environment.
    unsafe { std::env::set_var("KULISA_DATA_DIR", root.join("data")) };
    let r = match pollster::block_on(Renderer::headless(1280, 720)) {
        Ok(r) => r,
        Err(e) if std::env::var_os("KULISA_REQUIRE_GPU").is_some() => panic!("no GPU adapter: {e}"),
        Err(e) => return eprintln!("skipping: {e}"),
    };
    let dir = imported_game(&root);
    let mut g = Game::new(Assets::dir(&dir), r).unwrap_or_else(|e| panic!("{e}"));
    g.resize(1280, 720);
    frames(&mut g, 5);
    assert_eq!(g.shown_errors(), Vec::<String>::new());

    // Four buttons of 200, the spacer of 40 and four gaps of 10: 880, centered; 0.9 down.
    let (x, y, w, h): (f32, f32, f32, f32) =
        g.eval("t", "return kulisa.ui.bounds('main_menu', 'start')").unwrap();
    for (got, want) in [(x, 200.0), (y, 558.0), (w, 200.0), (h, 100.0)] {
        assert!((got - want).abs() < 0.5, "Start is at {x}, {y}, {w} x {h}");
    }

    let close = "require('game/actions').close_menu()";
    for (at, section) in [((510.0, 608.0), "load"), ((770.0, 608.0), "prefs"), ((1270.0, 10.0), "load")] {
        click(&mut g, at.0, at.1);
        assert_eq!(eval(&g, "require('game/state').menu:peek()"), section, "the button at {at:?}");
        g.eval::<()>("t", close).unwrap();
        frames(&mut g, 2);
    }
    click(&mut g, 980.0, 608.0);
    assert_eq!(eval(&g, "kulisa.ui.shown('confirm')"), "true", "Quit asks first");
    g.eval::<()>("t", "kulisa.ui.hide('confirm')").unwrap();
    frames(&mut g, 2);

    click(&mut g, 300.0, 608.0);
    frames(&mut g, 40);
    assert_eq!(eval(&g, "require('game/state').started"), "true");
    assert_eq!(eval(&g, "kulisa.ui.shown('main_menu')"), "false");
    assert_eq!(eval(&g, "require('game/state').line.text"), "Hello.");
    assert_eq!(g.shown_errors(), Vec::<String>::new());
    drop(g);
    let _ = std::fs::remove_dir_all(&root);
}
