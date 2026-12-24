//! classic-vn's tilt parallax on a device with motion sensors (headless, fed fake gravity).

use kulisa_lua::{Device, Game};
use kulisa_platform::{Assets, Motion};
use kulisa_render::Renderer;

const G: f32 = 9.80665;

fn frames(g: &mut Game, n: usize) {
    for _ in 0..n {
        g.frame(0.05);
    }
}

fn gravity(g: &mut Game, v: [f32; 3]) {
    g.set_motion(Some(Motion { rate: [0.0; 3], gravity: v }));
}

fn offset(g: &Game) -> (f32, f32) {
    g.eval("t", "return require('game/tilt').offset()").unwrap()
}

#[test]
fn tilting_a_phone_moves_the_scene() {
    let data = std::env::temp_dir().join(format!("kulisa-template-tilt-{}", std::process::id()));
    // SAFETY: this binary has one test; nothing else reads the environment.
    unsafe { std::env::set_var("KULISA_DATA_DIR", &data) };
    let r = match pollster::block_on(Renderer::headless(1280, 720)) {
        Ok(r) => r,
        Err(e) if std::env::var_os("KULISA_REQUIRE_GPU").is_some() => panic!("no GPU adapter: {e}"),
        Err(e) => {
            eprintln!("skipping: {e}");
            return;
        }
    };
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../templates/classic-vn");
    let device = Device { sensors: true, ..Default::default() };
    let mut g = Game::with_device(Assets::dir(dir), r, device).unwrap_or_else(|e| panic!("{e}"));
    g.resize(1280, 720);
    frames(&mut g, 2);
    assert!(g.eval::<bool>("t", "return require('game/tilt').on()").unwrap(), "on by default");
    assert!(g.sensors_wanted(), "the template asks for the sensors");
    let margin: f32 = g.eval("t", "return require('game/tilt').margin()").unwrap();
    assert!(margin > 0.0);

    // Held upright. That pose is neutral, whatever it is.
    gravity(&mut g, [0.0, -G, 0.0]);
    frames(&mut g, 20);
    let (x, y) = offset(&g);
    assert!(x.abs() < 0.5 && y.abs() < 0.5, "a steady pose is neutral: {x} {y}");

    // Leaning the right edge down by 10 degrees moves the camera right only.
    let a = 10f32.to_radians();
    gravity(&mut g, [G * a.sin(), -G * a.cos(), 0.0]);
    frames(&mut g, 10);
    let (x, y) = offset(&g);
    assert!(x > 8.0 && y.abs() < 1.0, "lean right: {x} {y}");
    let moved: f32 = g.eval("t", "return kulisa.camera.x - kulisa.config.display.width / 2").unwrap();
    assert!((moved - x).abs() < 0.01, "the camera moved by the offset: {moved} {x}");

    // Back level, then the top edge leaning away moves it up.
    gravity(&mut g, [0.0, -G, 0.0]);
    frames(&mut g, 60);
    gravity(&mut g, [0.0, -G * a.cos(), -G * a.sin()]);
    frames(&mut g, 10);
    let (x, y) = offset(&g);
    assert!(y < -8.0 && x.abs() < 2.0, "lean back: {x} {y}");

    // Lying down, the screen's left edge is the low one: that pose is neutral too, and leaning
    // still moves the camera sideways.
    gravity(&mut g, [-G, 0.0, 0.0]);
    frames(&mut g, 80);
    let (x, y) = offset(&g);
    assert!(x.abs() < 1.0 && y.abs() < 1.0, "neutral on the side: {x} {y}");
    gravity(&mut g, [-G * a.cos(), -G * a.sin(), 0.0]);
    frames(&mut g, 10);
    let (x, y) = offset(&g);
    assert!(x > 8.0 && y.abs() < 1.0, "lean on the side: {x} {y}");

    // Switched off in Preferences: the camera goes back and the sensors stop.
    g.eval::<()>("t", "require('game/tilt').set(false)").unwrap();
    gravity(&mut g, [G * a.sin(), -G * a.cos(), 0.0]);
    frames(&mut g, 40);
    let (x, y) = offset(&g);
    assert!(x == 0.0 && y == 0.0, "off: {x} {y}");
    assert!(!g.sensors_wanted());
    drop(g);
    let _ = std::fs::remove_dir_all(&data);
}
