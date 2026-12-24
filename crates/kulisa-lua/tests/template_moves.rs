//! Places, steps and moving transitions on the classic-vn template's stage, with a story and art
//! of its own (a copy of the template in a temporary folder). Every picture is a plain color, and
//! the checks look for it on the screen.

mod common;

use std::path::{Path, PathBuf};

use common::DevGame;
use kulisa_lua::Game;
use kulisa_render::{Image, Renderer};

const STORY: &str = r#"transform sway:
    pos_x 0.4 over 0.5
    pos_x 0.6 over 0.5
    repeat

transform float:
    y -216 over 0.5
    y 0 over 0.5
    repeat

label start:
    scene black
    show mila at left
    "left"
    show mila at truecenter
    "truecenter"
    show mila at corner
    "corner"
    show mila at offscreenright
    "offscreen"

    show mila at left:
        pos_x 0.58 over 1
    "walk"
    show mila happy
    "happy"
    show mila happy:
        at right over 1, opacity 0.5 over 0.5
    "two at once"
    show mila happy at sway
    "sway"
    show mila happy at left:
        opacity 1
    "still"

    show mila happy at right with move
    "move"
    show theo sad at left with moveinleft
    "enter"
    hide theo with moveoutleft
    "leave"
    scene white with fade
    show mila at center with moveinright
    "one after another"
    with hpunch
    "shake"

    show mila blink
    "blink"
    show mila once
    "once"
    show theo sad at left
    show theo at right
    "keeps the look"
    show mila
    "plain again"
    show theo at offscreenright
    with none
    show theo at right
    show mila at left
    with move
    "from outside"
    scene white with dissolve
    show mila happy at offscreenleft
    with none
    show mila happy at right
    with move
    "after another"

    scene hill
    "hill"
    show hill at left
    "left end"
    show hill:
        at right over 1
    "right end"
    scene peak
    "covers"
    scene peak
    "own size"
    scene bg dusk
    show mila glow
    "soft"

    scene white
    scene black with photo
    "photo"
    scene white with strips
    "strips"
    show mila at left
    animate mila float
    "floats"
"#;

const BLACK: [u8; 3] = [0, 0, 0];
const WHITE: [u8; 3] = [255, 255, 255];
const MILA: [u8; 3] = [255, 0, 0];
const HAPPY: [u8; 3] = [0, 255, 0];
const SAD: [u8; 3] = [0, 0, 255];
const WEST: [u8; 3] = [0, 255, 255];
const EAST: [u8; 3] = [255, 255, 0];
const DUSK: [u8; 3] = [32, 64, 96];

fn png(w: u32, h: u32, color: impl Fn(u32) -> [u8; 3]) -> Vec<u8> {
    let px = (0..w * h).flat_map(|i| {
        let [r, g, b] = color(i % w);
        [r, g, b, 255]
    });
    Image::from_straight_rgba(w, h, px.collect()).encode_png().unwrap()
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

fn run(g: &Game, src: &str) {
    g.eval::<()>("t", src).unwrap_or_else(|e| panic!("{src}: {e}"));
}

fn eval<T: mlua::FromLua>(g: &Game, src: &str) -> T {
    g.eval("t", &format!("return {src}")).unwrap_or_else(|e| panic!("{src}: {e}"))
}

/// Lets `secs` pass.
fn wait(g: &mut Game, secs: f32) {
    for _ in 0..(secs / 0.05).round() as i32 {
        g.frame(0.05);
    }
}

/// Goes on to the line `text`.
fn next(g: &Game, text: &str) {
    run(g, "kulisa.story.next()");
    assert_eq!(line(g), text);
}

fn line(g: &Game) -> String {
    eval(g, "require('game/state').line.text")
}

fn busy(g: &Game) -> bool {
    eval(g, "require('game/state').busy:peek()")
}

/// Where `color` is on the screen, as shares of it: its left, top, right and bottom end.
fn find(g: &mut Game, color: [u8; 3]) -> Option<[f32; 4]> {
    g.render();
    let img = g.renderer().read_pixels().unwrap();
    let mut found: Option<[u32; 4]> = None;
    for (i, px) in img.pixels.chunks(4).enumerate() {
        if px.iter().zip(color).all(|(a, b)| a.abs_diff(b) <= 2) {
            let (x, y) = (i as u32 % img.width, i as u32 / img.width);
            let [l, t, r, b] = found.unwrap_or([x, y, x + 1, y + 1]);
            found = Some([l.min(x), t.min(y), r.max(x + 1), b.max(y + 1)]);
        }
    }
    let (w, h) = (img.width as f32, img.height as f32);
    found.map(|[l, t, r, b]| [l as f32 / w, t as f32 / h, r as f32 / w, b as f32 / h])
}

/// Checks where the feet of a character in `color` are.
#[track_caller]
fn stands(g: &mut Game, color: [u8; 3], x: f32, y: f32) {
    let Some([l, _, r, b]) = find(g, color) else { panic!("{color:?} is not on the screen") };
    let at = ((l + r) / 2.0, b);
    assert!((at.0 - x).abs() < 0.03 && (at.1 - y).abs() < 0.01, "at {at:?}, not at {:?}", (x, y));
}

#[track_caller]
fn gone(g: &mut Game, color: [u8; 3]) {
    assert_eq!(find(g, color), None);
}

fn game(dir: &Path) -> Option<DevGame> {
    let r = match pollster::block_on(Renderer::headless(1280, 720)) {
        Ok(r) => r,
        Err(e) if std::env::var_os("KULISA_REQUIRE_GPU").is_some() => panic!("no GPU adapter: {e}"),
        Err(e) => {
            eprintln!("skipping: {e}");
            return None;
        }
    };
    let mut g = DevGame::new(dir, r);
    g.resize(1280, 720);
    run(
        &g,
        "errors = {}
        kulisa.on('error', function(m) table.insert(errors, m) end)
        local config = require('game/config')
        config.positions.corner = { align_x = 1, align_y = 0 }
        config.sprite_scale = {}
        config.frames['mila blink'] = { { 'mila', 0.5 }, { 'mila happy', 0.5 } }
        config.frames['mila once'] = { { 'mila', 0.3 }, { 'mila happy', 0.3 }, loop = false }
        config.frames['mila glow'] = { { 'mila', 0.5 }, { 'mila happy', 0.5, fade = 0.4 } }
        config.solids['bg dusk'] = '#204060'
        config.transitions.photo = { shader = 'shaders/fade.wgsl', time = 1, params = { 0, 0, 1, 0.2, 0.3 } }
        config.transitions.strips = {
            shader = 'shaders/wipe.wgsl', time = 1, params = { 6, 0.01, 4 }, mask = 'images/ramp.png',
        }
        -- Nothing may cover the pictures.
        require('game/state').hidden:set(true)
        require('game/actions').start()",
    );
    wait(&mut g, 0.1);
    Some(g)
}

#[test]
fn characters_move() {
    let dir: PathBuf = std::env::temp_dir().join(format!("kulisa-template-moves-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy_dir(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../templates/classic-vn")), &dir);
    for e in std::fs::read_dir(dir.join("story")).unwrap().flatten() {
        std::fs::remove_file(e.path()).unwrap();
    }
    std::fs::write(dir.join("story/s.kulisa"), STORY).unwrap();
    for (name, png) in [
        ("mila", png(200, 600, |_| MILA)),
        ("mila happy", png(200, 600, |_| HAPPY)),
        ("theo sad", png(200, 600, |_| SAD)),
        ("hill", png(2880, 1080, |x| if x < 1440 { WEST } else { EAST })),
        ("peak", png(3840, 2160, |x| if x < 1440 { WEST } else { EAST })),
        ("ramp", png(256, 1, |x| [255 - x as u8; 3])),
    ] {
        std::fs::write(dir.join(format!("images/{name}.png")), png).unwrap();
    }
    // SAFETY: this binary has one test; nothing else reads the environment.
    unsafe { std::env::set_var("KULISA_DATA_DIR", dir.join("data")) };
    let Some(mut g) = game(&dir) else { return };

    // Places.
    stands(&mut g, MILA, 0.18, 1.0);
    next(&g, "truecenter");
    stands(&mut g, MILA, 0.5, 0.5 + 300.0 / 1080.0);
    next(&g, "corner");
    stands(&mut g, MILA, 1.0 - 100.0 / 1920.0, 600.0 / 1080.0);
    next(&g, "offscreen");
    gone(&mut g, MILA);
    // Out of sight in a window that shows more, too.
    g.resize(1680, 720);
    wait(&mut g, 0.1);
    gone(&mut g, MILA);
    g.resize(1280, 720);
    wait(&mut g, 0.1);

    // Steps. A new look goes on with what the old one was doing.
    next(&g, "walk");
    stands(&mut g, MILA, 0.18, 1.0);
    wait(&mut g, 0.5);
    stands(&mut g, MILA, 0.38, 1.0);
    next(&g, "happy");
    gone(&mut g, MILA);
    wait(&mut g, 0.25);
    stands(&mut g, HAPPY, 0.48, 1.0);
    wait(&mut g, 0.5);
    stands(&mut g, HAPPY, 0.58, 1.0);
    // Back where the step ended, at once.
    run(&g, "kulisa.story.rollback()");
    assert_eq!(line(&g), "walk");
    stands(&mut g, MILA, 0.58, 1.0);
    next(&g, "happy");
    next(&g, "two at once");
    wait(&mut g, 0.5);
    let half = [0, 188, 0]; // light, half of it
    stands(&mut g, half, 0.7, 1.0);
    wait(&mut g, 0.5);
    stands(&mut g, half, 0.82, 1.0);
    run(&g, "kulisa.save.write('two')");
    // Steps that repeat go on until something else moves her.
    next(&g, "sway");
    wait(&mut g, 1.5);
    stands(&mut g, half, 0.4, 1.0);
    wait(&mut g, 0.5);
    stands(&mut g, half, 0.6, 1.0);
    next(&g, "still");
    for _ in 0..3 {
        stands(&mut g, HAPPY, 0.18, 1.0);
        wait(&mut g, 0.4);
    }

    // Transitions that move.
    next(&g, "move");
    stands(&mut g, HAPPY, 0.18, 1.0);
    wait(&mut g, 0.25);
    stands(&mut g, HAPPY, 0.5, 1.0);
    assert!(busy(&g));
    wait(&mut g, 0.3);
    stands(&mut g, HAPPY, 0.82, 1.0);
    assert!(!busy(&g));
    next(&g, "enter");
    gone(&mut g, SAD);
    wait(&mut g, 0.6);
    stands(&mut g, SAD, 0.18, 1.0);
    next(&g, "leave");
    wait(&mut g, 0.2);
    let on_the_way = find(&mut g, SAD).expect("still leaving")[2];
    assert!(on_the_way < 0.18 && on_the_way > 0.05, "{on_the_way}");
    wait(&mut g, 0.4);
    gone(&mut g, SAD);

    // The second transition waits for the first, and the line for both.
    next(&g, "one after another");
    wait(&mut g, 0.95);
    gone(&mut g, HAPPY);
    gone(&mut g, MILA);
    wait(&mut g, 0.2);
    assert!(busy(&g));
    // A click ends the one that runs.
    run(
        &g,
        "local hidden = require('game/state').hidden
        hidden:set(false)
        require('game/flow').advance()
        hidden:set(true)",
    );
    wait(&mut g, 0.05);
    stands(&mut g, MILA, 0.5, 1.0);
    assert!(!busy(&g) && find(&mut g, WHITE).is_some());
    next(&g, "shake");
    wait(&mut g, 0.1);
    assert!(eval::<f32>(&g, "kulisa.camera.shake_x") < -10.0);
    wait(&mut g, 0.25);
    assert_eq!(eval::<f32>(&g, "kulisa.camera.shake_x"), 0.0);

    // A picture made of two, and one that is found by what was there before.
    next(&g, "blink");
    stands(&mut g, MILA, 0.5, 1.0);
    wait(&mut g, 0.6);
    stands(&mut g, HAPPY, 0.5, 1.0);
    wait(&mut g, 0.5);
    stands(&mut g, MILA, 0.5, 1.0);
    next(&g, "once");
    stands(&mut g, MILA, 0.5, 1.0);
    for _ in 0..2 {
        wait(&mut g, 0.5);
        stands(&mut g, HAPPY, 0.5, 1.0);
    }
    next(&g, "keeps the look");
    stands(&mut g, SAD, 0.82, 1.0);
    next(&g, "plain again");
    wait(&mut g, 0.6);
    stands(&mut g, MILA, 0.5, 1.0);

    // `none` puts him outside at once, and the next transition starts there.
    let outside = 1.0 + 100.0 / 1920.0;
    next(&g, "from outside");
    gone(&mut g, SAD);
    wait(&mut g, 0.25);
    stands(&mut g, SAD, (outside + 0.82) / 2.0, 1.0);
    stands(&mut g, MILA, (0.5 + 0.18) / 2.0, 1.0);
    wait(&mut g, 0.3);
    stands(&mut g, SAD, 0.82, 1.0);
    next(&g, "after another");
    wait(&mut g, 0.5);
    gone(&mut g, HAPPY);
    wait(&mut g, 0.25);
    stands(&mut g, HAPPY, (1.0 - outside + 0.82) / 2.0, 1.0);
    wait(&mut g, 0.3);
    assert!(!busy(&g));

    // Backgrounds are places too.
    next(&g, "hill");
    assert_eq!(find(&mut g, WEST).unwrap()[2], 0.5);
    next(&g, "left end");
    assert_eq!(find(&mut g, WEST).unwrap()[2], 0.75);
    next(&g, "right end");
    wait(&mut g, 0.5);
    assert_eq!(find(&mut g, EAST).unwrap()[0], 0.5);
    wait(&mut g, 0.6);
    assert_eq!(find(&mut g, EAST).unwrap()[0], 0.25);
    next(&g, "covers");
    assert_eq!(find(&mut g, WEST).unwrap()[2], 0.375);
    run(&g, "require('game/config').background_scale = 1");
    next(&g, "own size");
    assert_eq!(find(&mut g, WEST).unwrap()[2], 0.25);

    // A color with a name, and a picture that changes softly.
    next(&g, "soft");
    assert_eq!(find(&mut g, DUSK), Some([0.0, 0.0, 1.0, 1.0]));
    stands(&mut g, MILA, 0.5, 1.0);
    wait(&mut g, 0.7);
    gone(&mut g, MILA);
    gone(&mut g, HAPPY);
    wait(&mut g, 0.25);
    stands(&mut g, HAPPY, 0.5, 1.0);

    // Quickly to a color, which stays for a while, and slowly to the new scene.
    let all = Some([0.0, 0.0, 1.0, 1.0]);
    next(&g, "photo");
    wait(&mut g, 0.1);
    assert_eq!(find(&mut g, [188, 188, 255]), all);
    for _ in 0..2 {
        wait(&mut g, 0.15);
        assert_eq!(find(&mut g, SAD), all);
    }
    wait(&mut g, 0.35);
    assert_eq!(find(&mut g, [0, 0, 188]), all);
    wait(&mut g, 0.3);
    assert_eq!(find(&mut g, BLACK), all);
    // Along an image, lighter parts first, four times across the screen.
    next(&g, "strips");
    wait(&mut g, 0.5);
    let ends = |b: Option<[f32; 4]>| b.map(|[l, _, r, _]| [l, r].map(|x| (x * 40.0).round() / 40.0));
    assert_eq!(ends(find(&mut g, WHITE)), Some([0.0, 0.875]));
    assert_eq!(ends(find(&mut g, BLACK)), Some([0.125, 1.0]));

    // What `animate` repeats goes on after a load.
    next(&g, "floats");
    run(&g, "kulisa.save.write('floats')");
    run(&g, "require('game/actions').load('two')");
    wait(&mut g, 0.1);
    stands(&mut g, half, 0.82, 1.0);
    assert!(find(&mut g, BLACK).is_some());
    run(&g, "require('game/actions').load('floats')");
    for feet in [0.8, 1.0, 0.8] {
        wait(&mut g, 0.5);
        stands(&mut g, MILA, 0.18, feet);
    }
    let errors: Vec<String> = eval(&g, "errors");
    assert!(errors.is_empty(), "{errors:?}");
    drop(g);

    // An older game that took over the scripts, but not what is new in the config.
    let config = std::fs::read_to_string(dir.join("game/config.luau")).unwrap();
    let old = "config.background_positions, config.solids, config.frames = nil, nil, nil\nreturn config";
    std::fs::write(dir.join("game/config.luau"), config.replace("return config", old)).unwrap();
    let story = "label start:\n    scene black\n    scene hill\n    show mila at left:\n        pos_x 0.7 over 1\n    \"Hi.\"\n";
    std::fs::write(dir.join("story/s.kulisa"), story).unwrap();
    let mut g = game(&dir).unwrap();
    assert_eq!(find(&mut g, WEST).unwrap()[2], 0.5);
    wait(&mut g, 1.0);
    stands(&mut g, MILA, 0.7, 1.0);
    let errors: Vec<String> = eval(&g, "errors");
    assert!(errors.is_empty(), "{errors:?}");
    drop(g);
    let _ = std::fs::remove_dir_all(&dir);
}
