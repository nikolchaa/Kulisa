//! For the tests that play games. Not every one of them uses all of it.
#![allow(dead_code)]

use std::ops::{Deref, DerefMut};
use std::path::PathBuf;

use kulisa_lua::{Device, Game};
use kulisa_platform::Assets;
use kulisa_render::Renderer;

/// A game that runs like with `kulisa run`, where the engine tells about mistakes in its files,
/// like a misspelled option. The test fails at its end if there were any.
pub struct DevGame(Game);

impl DevGame {
    /// Like [`Game::new`].
    pub fn new(dir: impl Into<PathBuf>, renderer: Renderer) -> DevGame {
        Self::with_device(dir, renderer, Device { can_quit: true, ..Default::default() })
    }

    /// Like [`Game::with_device`].
    pub fn with_device(dir: impl Into<PathBuf>, renderer: Renderer, device: Device) -> DevGame {
        let game = Game::start(Assets::dir(dir), renderer, device, true);
        assert_eq!(game.shown_errors(), [""; 0]);
        DevGame(game)
    }
}

impl Deref for DevGame {
    type Target = Game;

    fn deref(&self) -> &Game {
        &self.0
    }
}

impl DerefMut for DevGame {
    fn deref_mut(&mut self) -> &mut Game {
        &mut self.0
    }
}

impl Drop for DevGame {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            assert_eq!(self.hints(), [""; 0]);
        }
    }
}
