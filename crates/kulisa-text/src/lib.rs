//! Text: shaping, glyph caching, typewriter and per-glyph effects. The markup it shows is parsed
//! in `kulisa-core`, so tools can read it without a GPU.

pub mod layout;
pub mod textbox;

pub use kulisa_core::markup::{self, MarkupError, Rich, escape, fill, parse};
pub use layout::{Align, Glyph, GlyphSink, TextLayout, TextStyle, TextSystem};
pub use textbox::{TextBox, Typewriter};
