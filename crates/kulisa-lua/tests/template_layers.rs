//! Layered characters on the classic-vn template's stage, with a story and art of its own (a
//! copy of the template in a temporary folder). The checks read the rendered picture.

use std::path::{Path, PathBuf};

use kulisa_lua::Game;
use kulisa_platform::Assets;
use kulisa_render::{Image, Renderer};

// `doll` is layered; `cat` is a plain image per look.
const STORY: &str = r#"label start:
    scene black
    show doll serious
    show doll
    "One."
    show doll shut
    "Two."
    show doll crown
    "Three."
    show doll cheery
    "Four."
    hide doll
    show doll
    "Five."
    show doll serious crown
    show cat happy at left
    "Six."
    scene black
    show doll
    show cat happy at left
    show cat neutral
    "Seven."
"#;

const WHITE: [u8; 3] = [255, 255, 255];
const BLACK: [u8; 3] = [0, 0, 0];
const OPEN: [u8; 3] = [255, 0, 0];
const SHUT: [u8; 3] = [0, 255, 0];
const SMILE: [u8; 3] = [0, 0, 255];
const FROWN: [u8; 3] = [255, 255, 0];
const CROWN: [u8; 3] = [255, 0, 255];
const HAPPY: [u8; 3] = [0, 255, 255];
const NEUTRAL: [u8; 3] = [255, 0, 0];

/// A 300x900 image with `color` in rows `from..to`, see-through elsewhere.
fn band(color: [u8; 3], from: u32, to: u32) -> Vec<u8> {
    let px: Vec<u8> = (0..300 * 900)
        .flat_map(|i| {
            let alpha = if (from..to).contains(&(i / 300)) { 255 } else { 0 };
            [color[0], color[1], color[2], alpha]
        })
        .collect();
    Image::from_straight_rgba(300, 900, px).encode_png().unwrap()
}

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
    run(&g, "errors = {}; kulisa.on('error', function(m) table.insert(errors, m) end)");
    run(
        &g,
        "require('game/config').looks.doll = { default = 'calm', calm = 'open smile', \
         serious = 'open frown', cheery = 'open smile' }",
    );
    frames(&mut g, 2);
    Some(g)
}

fn run(g: &Game, src: &str) {
    g.eval::<()>("t", src).unwrap_or_else(|e| panic!("{src}: {e}"));
}

fn eval<T: mlua::FromLua>(g: &Game, src: &str) -> T {
    g.eval("t", &format!("return {src}")).unwrap_or_else(|e| panic!("{src}: {e}"))
}

fn frames(g: &mut Game, n: usize) {
    for _ in 0..n {
        g.frame(0.05);
    }
}

fn line(g: &Game) -> String {
    eval(g, "require('game/state').line and require('game/state').line.text or ''")
}

/// Runs `src`, then checks the line and what the picture shows: `doll`'s eyes, mouth and hat
/// bands in the middle, and `cat` on the left. White is the doll's bare base.
fn expect(g: &mut Game, src: &str, text: &str, doll: [[u8; 3]; 3], cat: [u8; 3]) {
    run(g, src);
    frames(g, 40);
    assert_eq!(line(g), text, "after {src}");
    g.render();
    let img = g.renderer().read_pixels().unwrap();
    let at = |x: u32, y: u32| -> [u8; 3] {
        img.pixels[((y * img.width + x) * 4) as usize..][..3].try_into().unwrap()
    };
    // The images' feet are on the bottom edge of the 1920x1080 design, shown at 2/3.
    let rows = [50, 150, 250].map(|y| (180 + y) * 2 / 3);
    assert_eq!(rows.map(|y| at(640, y)), doll, "doll at `{text}` after {src}");
    assert_eq!(at(230, rows[0]), cat, "cat at `{text}` after {src}");
}

#[test]
fn layered_characters_keep_their_looks() {
    let dir: PathBuf = std::env::temp_dir().join(format!("kulisa-template-layers-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy_dir(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../templates/classic-vn")), &dir);
    for e in std::fs::read_dir(dir.join("story")).unwrap().flatten() {
        std::fs::remove_file(e.path()).unwrap();
    }
    std::fs::write(dir.join("story/s.kulisa"), STORY).unwrap();
    for (path, png) in [
        ("doll/base.png", band(WHITE, 0, 900)),
        ("doll/1_eyes/open.png", band(OPEN, 0, 100)),
        ("doll/1_eyes/shut.png", band(SHUT, 0, 100)),
        ("doll/2_mouth/smile.png", band(SMILE, 100, 200)),
        ("doll/2_mouth/frown.png", band(FROWN, 100, 200)),
        ("doll/3_hat/crown.png", band(CROWN, 200, 300)),
        ("cat happy.png", band(HAPPY, 0, 900)),
        // Only a band: nothing of `cat happy` may show around it.
        ("cat neutral.png", band(NEUTRAL, 0, 100)),
    ] {
        let path = dir.join("images").join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, png).unwrap();
    }
    // SAFETY: this binary has one test; nothing else reads the environment.
    unsafe { std::env::set_var("KULISA_DATA_DIR", dir.join("data")) };
    let Some(mut g) = game(&dir) else { return };

    let next = "kulisa.story.next()";
    let back = "kulisa.story.rollback()";
    let forward = "kulisa.story.roll_forward()";
    let one = [OPEN, FROWN, WHITE];
    let two = [SHUT, FROWN, WHITE];
    let three = [SHUT, FROWN, CROWN];
    let four = [OPEN, SMILE, CROWN];
    let fresh = [OPEN, SMILE, WHITE];

    // Two shows before the first line: the bare one keeps the look of the first.
    expect(&mut g, "require('game/actions').start()", "One.", one, BLACK);
    expect(&mut g, next, "Two.", two, BLACK);
    expect(&mut g, next, "Three.", three, BLACK);
    // A look that stands for several replaces the layers it covers, and no others.
    expect(&mut g, next, "Four.", four, BLACK);
    run(&g, "kulisa.save.write('four')");
    expect(&mut g, back, "Three.", three, BLACK);
    expect(&mut g, back, "Two.", two, BLACK);
    expect(&mut g, forward, "Three.", three, BLACK);
    // Playing on from a rollback keeps what was there.
    expect(&mut g, next, "Four.", four, BLACK);
    expect(&mut g, next, "Five.", fresh, BLACK);
    expect(&mut g, next, "Six.", [OPEN, FROWN, CROWN], HAPPY);
    // `scene` forgets; a plain image replaces the one before.
    expect(&mut g, next, "Seven.", fresh, NEUTRAL);
    expect(&mut g, back, "Six.", [OPEN, FROWN, CROWN], HAPPY);
    expect(&mut g, "require('game/actions').load('four')", "Four.", four, BLACK);
    let errors: Vec<String> = eval(&g, "errors");
    assert!(errors.is_empty(), "{errors:?}");
    drop(g);

    // The same picture in a game started afresh.
    let Some(mut g) = game(&dir) else { return };
    expect(&mut g, "require('game/actions').load('four')", "Four.", four, BLACK);
    expect(&mut g, next, "Five.", fresh, BLACK);
    let errors: Vec<String> = eval(&g, "errors");
    assert!(errors.is_empty(), "{errors:?}");
    drop(g);
    let _ = std::fs::remove_dir_all(&dir);
}
