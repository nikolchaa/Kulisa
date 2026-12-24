//! The Kulisa launcher. It is itself a Kulisa game: its screens (`game/`) are Luau using
//! `kulisa.ui`, run by the engine like any game, plus the `launcher` table ([`host`]) that only
//! this program adds. Everything it does to games, it does by running the `kulisa` command.
//!
//! `kulisa-launcher [--dev]`: `--dev` reloads the screens when `game/` changes (engine source).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
mod host;

#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
fn main() {
    use std::path::PathBuf;

    use kulisa_platform::Assets;

    // A release has the screens beside the program; the engine's source has them in `game/`.
    let exe_dir = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from));
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("game");
    let screens = exe_dir
        .iter()
        .flat_map(|d| [d.join("launcher"), d.join("launcher.kpak")])
        .chain([source])
        .find(|p| p.exists());
    let assets = match screens {
        Some(p) if p.is_dir() => Ok(Assets::dir(p)),
        Some(p) => std::fs::read(&p)
            .map_err(|e| format!("{}: {e}", p.display()))
            .and_then(|bytes| Assets::pack_in(bytes, p.parent().map_or_else(|| ".".into(), PathBuf::from))),
        None => Err("the launcher's screens are missing (launcher.kpak beside the program)".into()),
    };
    let dev = std::env::args().skip(1).any(|a| a == "--dev");
    kulisa_runtime::run_hosted(assets, dev, std::rc::Rc::new(host::install));
}

#[cfg(any(target_os = "android", target_os = "ios", target_arch = "wasm32"))]
fn main() {}

/// The launcher's screens on a headless renderer, with the real `launcher` table.
#[cfg(all(test, not(any(target_os = "android", target_os = "ios", target_arch = "wasm32"))))]
mod tests {
    use std::path::PathBuf;
    use std::rc::Rc;

    use glam::Vec2;
    use kulisa_lua::{Device, Game, HostApi};
    use kulisa_platform::Assets;

    fn launcher(name: &str) -> Option<(Game, PathBuf)> {
        let r = match pollster::block_on(kulisa_render::Renderer::headless(1200, 760)) {
            Ok(r) => r,
            Err(e) if std::env::var_os("KULISA_REQUIRE_GPU").is_some() => panic!("no GPU adapter: {e}"),
            Err(e) => {
                eprintln!("skipping: {e}");
                return None;
            }
        };
        let tmp = std::env::temp_dir().join(format!("kulisa-launcher-ui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        // SAFETY: tests in this module set it to the same kind of value before starting a game.
        unsafe { std::env::set_var("KULISA_DATA_DIR", tmp.join("data")) };
        let host: HostApi = Rc::new(crate::host::install);
        let game = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("game");
        let device = Device { can_quit: true, ..Default::default() };
        // Like a development run, which tells about mistakes in the launcher's own files.
        let mut g = Game::start_with(Assets::dir(game), r, device, true, Some(&host));
        g.resize(1200, 760);
        g.frame(0.05);
        Some((g, tmp))
    }

    fn click(g: &mut Game, screen: &str, id: &str) {
        let (x, y, w, h): (f32, f32, f32, f32) = g
            .eval("t", &format!("return kulisa.ui.bounds({screen:?}, {id:?})"))
            .unwrap_or_else(|e| panic!("{id}: {e}"));
        g.pointer_moved(Some(Vec2::new(x + w / 2.0, y + h / 2.0)));
        g.pressed("left");
        g.released("left");
        g.frame(0.05);
        g.frame(0.05);
    }

    #[test]
    fn opens_and_closes_the_dialogs() {
        let Some((mut g, tmp)) = launcher("dialogs") else { return };
        let shown = |g: &Game| g.eval::<bool>("t", "return kulisa.ui.shown('dialog')").unwrap();
        assert!(!shown(&g));
        for (open, close) in [("Settings", "Cancel"), ("New project", "Cancel"), ("Import Ren'Py", "Cancel")]
        {
            click(&mut g, "main", open);
            assert!(shown(&g), "{open} opens its dialog");
            click(&mut g, "dialog", close);
            assert!(!shown(&g), "{close} closes it");
        }
        assert_eq!(g.shown_errors(), [""; 0]);
        let _ = std::fs::remove_dir_all(tmp);
    }
}
