//! The classic-vn template's `input` prompt and a change of language, with a story of its own (a
//! copy of the template in a temporary folder).

use std::path::{Path, PathBuf};

use kulisa_lua::Game;
use kulisa_platform::Assets;
use kulisa_render::Renderer;

const STORY: &str = r#"default name = "Lydia"
define me = Character("[name]")

label start:
    "Before."
    input name "Your name?"
    me "I am [name]."
    "After."
"#;

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        let dest = to.join(e.file_name());
        if p.is_dir() {
            copy_dir(&p, &dest);
        } else {
            std::fs::copy(&p, &dest).unwrap();
        }
    }
}

fn game(dir: &Path) -> Option<Game> {
    let r = match pollster::block_on(Renderer::headless(1280, 720)) {
        Ok(r) => r,
        Err(e) if std::env::var_os("KULISA_REQUIRE_GPU").is_some() => panic!("no GPU adapter: {e}"),
        Err(e) => {
            eprintln!("skipping: {e}");
            return None;
        }
    };
    let mut g = Game::new(Assets::dir(dir), r).unwrap_or_else(|e| panic!("{e}"));
    g.resize(1280, 720);
    Some(g)
}

fn frames(g: &mut Game, n: usize) {
    for _ in 0..n {
        g.frame(0.05);
    }
}

fn press(g: &mut Game, key: &str) {
    g.key(key, true);
    g.key(key, false);
    frames(g, 2);
}

fn eval<T: mlua::FromLua>(g: &Game, src: &str) -> T {
    g.eval("t", &format!("return {src}")).unwrap_or_else(|e| panic!("{src}: {e}"))
}

fn line(g: &Game) -> String {
    eval(g, "require('game/state').line and require('game/state').line.text or ''")
}

/// Whether the game menu shows `text` anywhere.
fn menu_shows(g: &Game, text: &str) -> bool {
    let find = format!(
        "local function has(n)
            if n.kind == 'text' and n.text:find('{text}', 1, true) then return true end
            for _, child in n:children() do if has(child) then return true end end
            return false
        end
        return has(kulisa.ui.layer('game_menu'))"
    );
    g.eval("t", &find).unwrap()
}

/// Finishes the line and moves on, as Space does twice.
fn advance(g: &mut Game) {
    frames(g, 30);
    press(g, "space");
    press(g, "space");
    frames(g, 10);
}

#[test]
fn prompts_take_typing_and_survive_rollback() {
    let dir: PathBuf = std::env::temp_dir().join(format!("kulisa-template-input-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy_dir(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../templates/classic-vn")), &dir);
    for e in std::fs::read_dir(dir.join("story")).unwrap().flatten() {
        std::fs::remove_file(e.path()).unwrap();
    }
    std::fs::write(dir.join("story/s.kulisa"), STORY).unwrap();
    std::fs::create_dir_all(dir.join("lang")).unwrap();
    std::fs::write(dir.join("lang/de.txt"), "language = Deutsch\n\nHistory\n= Verlauf\n").unwrap();
    // SAFETY: this binary has one test; nothing else reads the environment.
    unsafe {
        std::env::set_var("KULISA_DATA_DIR", dir.join("data"));
        std::env::set_var("KULISA_LANG", "de");
    }
    let Some(mut g) = game(&dir) else { return };
    g.eval::<()>("t", "errors = {}; kulisa.on('error', function(m) table.insert(errors, m) end)").unwrap();
    frames(&mut g, 2);
    g.eval::<()>("t", "require('game/actions').start()").unwrap();
    frames(&mut g, 40);
    assert_eq!(line(&g), "Before.");
    advance(&mut g);
    assert!(eval::<bool>(&g, "kulisa.ui.shown('prompt')"), "at the prompt: {}", line(&g));
    assert_eq!(line(&g), "Your name?");
    frames(&mut g, 2);
    assert!(eval::<bool>(&g, "kulisa.input.text_active()"), "typing starts at once");

    // Rolling back mid-edit leaves the field; Enter and Space then do nothing odd.
    g.text_input("x");
    g.wheel(1.0);
    frames(&mut g, 5);
    assert!(!eval::<bool>(&g, "kulisa.ui.shown('prompt')"));
    assert!(!eval::<bool>(&g, "kulisa.input.text_active()"), "the field stopped with its screen");
    assert_eq!(line(&g), "Before.");
    press(&mut g, "enter");
    advance(&mut g);
    assert!(eval::<bool>(&g, "kulisa.ui.shown('prompt')"), "asked again: {}", line(&g));

    // Clear the field, type a name with markup in it, answer.
    frames(&mut g, 2);
    for _ in 0..8 {
        press(&mut g, "backspace");
    }
    g.text_input("{b}Sam[x");
    press(&mut g, "enter");
    frames(&mut g, 30);
    assert_eq!(line(&g), "I am {{b}}Sam[x.", "shows as typed");
    let who: String = eval(&g, "require('game/state').line.who.name");
    assert_eq!(who, "{{b}}Sam[x");
    g.render();
    advance(&mut g);
    assert_eq!(line(&g), "After.");

    // Every text of an open menu follows the language.
    g.eval::<()>("t", "require('game/actions').open_menu('history')").unwrap();
    frames(&mut g, 2);
    assert!(menu_shows(&g, "Verlauf") && !menu_shows(&g, "History"));
    g.eval::<()>("t", "kulisa.lang.set('en')").unwrap();
    frames(&mut g, 2);
    assert!(menu_shows(&g, "History") && !menu_shows(&g, "Verlauf"));
    let errors: Vec<String> = eval(&g, "errors");
    assert!(errors.is_empty(), "{errors:?}");
    drop(g);
    let _ = std::fs::remove_dir_all(&dir);
}
