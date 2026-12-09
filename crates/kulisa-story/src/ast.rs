//! Syntax tree of one `.kulisa` file. Luau parts (conditions, `$` lines, `lua:` blocks,
//! `define`/`default` values) are kept as source text and compiled by the host.

use crate::Loc;

/// Words that start statements; they cannot be character names.
pub const KEYWORDS: &[&str] = &[
    "label",
    "define",
    "default",
    "jump",
    "call",
    "return",
    "menu",
    "if",
    "elif",
    "else",
    "scene",
    "show",
    "hide",
    "with",
    "play",
    "stop",
    "pause",
    "lua",
    "pass",
    "animate",
    "transform",
    "movie",
    "input",
];

/// The table of data kept across playthroughs and saves (`persistent.seen_ending`). Its
/// fields can have defaults (`default persistent.seen_ending = false`); the name itself is
/// reserved.
pub const PERSISTENT: &str = "persistent";

#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub name: String,
    pub defines: Vec<Binding>,
    pub defaults: Vec<Binding>,
    /// Top-level `lua:` blocks, run once at start.
    pub init: Vec<Code>,
    pub transforms: Vec<Transform>,
    pub labels: Vec<Label>,
}

/// `transform name:`, an animation `animate` plays on a shown image.
#[derive(Clone, Debug, PartialEq)]
pub struct Transform {
    pub name: String,
    pub loc: Loc,
    pub steps: Vec<TransformStep>,
    /// How many times to play; 0 forever (`repeat` with no number).
    pub times: u32,
}

/// One line of a transform: properties reached together, or a pause when there are none.
#[derive(Clone, Debug, PartialEq)]
pub struct TransformStep {
    /// `x`, `y`, `rotation` (degrees), `scale`, `scale_x`, `scale_y`, `opacity`.
    pub props: Vec<(String, f32)>,
    pub time: f32,
    pub ease: Option<String>,
}

/// `define name = expr` (constant) or `default name = expr` (saved story variable).
#[derive(Clone, Debug, PartialEq)]
pub struct Binding {
    pub name: String,
    pub expr: String,
    pub loc: Loc,
    pub expr_loc: Loc,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Code {
    pub code: String,
    pub loc: Loc,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub name: String,
    pub loc: Loc,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stmt {
    pub kind: StmtKind,
    pub loc: Loc,
    /// The statement's first line, trimmed; its hash identifies the statement in saves.
    pub source: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Say {
    /// Character name and where it was written.
    pub who: Option<(String, Loc)>,
    /// Looks after the name (`mila happy -tears "..."`): the speaker's image takes them, as in
    /// Ren'Py; a word with `-` in front takes that look off. Words after an `@` word last for this
    /// line only.
    pub looks: Vec<String>,
    pub text: String,
    pub text_loc: Loc,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub text: String,
    pub text_loc: Loc,
    pub guard: Option<(String, Loc)>,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Branch {
    /// `None` for `else`.
    pub cond: Option<(String, Loc)>,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StmtKind {
    Say(Say),
    Menu {
        caption: Option<Say>,
        choices: Vec<Choice>,
    },
    If {
        branches: Vec<Branch>,
    },
    Jump {
        target: String,
        target_loc: Loc,
    },
    Call {
        target: String,
        target_loc: Loc,
    },
    Return,
    /// Does nothing (a block that must not be empty yet).
    Pass,
    /// `$ code` or a `lua:` block.
    Lua(Code),
    Scene {
        image: Vec<String>,
        with: Option<String>,
    },
    Show {
        image: Vec<String>,
        at: Option<String>,
        with: Option<String>,
    },
    Hide {
        tag: String,
        with: Option<String>,
    },
    With(String),
    Play {
        channel: String,
        file: String,
        fade: Option<f32>,
        looping: Option<bool>,
    },
    Stop {
        channel: String,
        fade: Option<f32>,
    },
    Pause(Option<f32>),
    /// `movie "intro.mp4"`: plays a video and waits for it.
    Movie(String),
    /// `input name "Prompt"`: asks the player to type, and stores the text in story variable
    /// `name` (or nowhere, without a name).
    Input {
        var: Option<(String, Loc)>,
        prompt: Say,
    },
    /// `animate tag name`, or `animate tag` to stop.
    Animate {
        tag: String,
        transform: Option<(String, Loc)>,
    },
}
