//! Luau scripting. The only crate that talks to `mlua`; every binding wraps a public Rust API.
//! Programs that embed the engine add their own functions through [`HostApi`], with the
//! re-exported `mlua`.

mod game;
mod story;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod web;

pub use game::{Device, FormFactor, Game, HostApi, Orientation, Requests, SpeechRequest};
pub use mlua;
pub use story::StoryHost;
