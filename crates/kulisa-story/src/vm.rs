//! The story VM: runs bytecode until it needs the player, records checkpoints for
//! rollback, and saves positions that survive script edits.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::sync::Arc;

use kulisa_core::Value;

use crate::compile::{Chunk, ChunkId, Op, Program, SayOp, TextPart};
use crate::diag::Loc;
use crate::moves::{Moves, PLACE, Pose, pose};

/// Evaluates the Luau parts of a story. `kulisa-lua` implements it; tests use a fake.
pub trait Host {
    /// Binds a `define` constant (not saved).
    fn define(&mut self, name: &str, chunk: &Chunk) -> Result<(), String>;
    /// Sets a story variable from `chunk` unless it already has a value. `name` may be a field
    /// of the persistent data (`persistent.seen_ending`), which is filled in the same way.
    fn set_default(&mut self, name: &str, chunk: &Chunk) -> Result<(), String>;
    fn eval(&mut self, chunk: &Chunk) -> Result<Value, String>;
    fn exec(&mut self, chunk: &Chunk) -> Result<(), String>;
    /// Story variables as plain data (for checkpoints and saves).
    fn snapshot(&mut self) -> Result<Value, String>;
    fn restore(&mut self, vars: &Value) -> Result<(), String>;
    /// Sets story variable `name` (what the player typed at an `input`).
    fn set(&mut self, name: &str, value: Value) -> Result<(), String>;
    /// Joins a line's own parts and the values filled into it (marked `true`).
    fn fill(&self, parts: &[(String, bool)]) -> String {
        parts.iter().map(|(part, _)| part.as_str()).collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Speaker {
    /// The name used in the script (`mila`).
    pub id: String,
    /// What it was defined as (e.g. a table with `name` and `color`).
    pub data: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub who: Option<Speaker>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    /// Pass this to [`Vm::choose`].
    pub index: usize,
    pub text: String,
}

/// What the runtime should do next.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Show a line and wait for the player.
    Say(Line),
    /// Show choices and wait for [`Vm::choose`]. Choices whose condition is false are left out.
    Menu {
        caption: Option<Line>,
        items: Vec<MenuItem>,
    },
    /// Wait for the player, or `secs` if given.
    Pause(Option<f32>),
    /// Play this video, then continue. A load or rollback onto it plays it again.
    Movie(String),
    Scene {
        image: Vec<String>,
        at: Option<String>,
        with: Option<String>,
        /// The steps to play from there, over the ones it plays now.
        moves: Option<Arc<Moves>>,
    },
    Show {
        image: Vec<String>,
        /// [`Shown::earlier`] after this `show`.
        earlier: Vec<String>,
        at: Option<String>,
        with: Option<String>,
        moves: Option<Arc<Moves>>,
        /// Whether this is the scene's picture, behind the others.
        background: bool,
    },
    Hide {
        tag: String,
        with: Option<String>,
        background: bool,
    },
    With(String),
    /// Play the `transform` on what is shown as `tag`; `None` stops what it plays.
    Animate {
        tag: String,
        transform: Option<String>,
        background: bool,
    },
    Play {
        channel: String,
        file: String,
        fade: Option<f32>,
        looping: bool,
    },
    Stop {
        channel: String,
        fade: Option<f32>,
    },
    /// Ask the player to type and wait for [`Vm::answer`]. `value` is what the variable holds
    /// now (empty when nothing), to start the field with.
    Input {
        prompt: Line,
        var: Option<String>,
        value: String,
    },
    /// The story finished.
    End,
}

impl Event {
    /// Whether the story waits for a decision ([`Vm::choose`] or [`Vm::answer`]), not for `next`.
    fn decides(&self) -> bool {
        matches!(self, Event::Menu { .. } | Event::Input { .. })
    }

    /// Whether the runtime must wait before calling [`Vm::next`] again.
    pub fn blocks(&self) -> bool {
        matches!(
            self,
            Event::Say(_)
                | Event::Menu { .. }
                | Event::Input { .. }
                | Event::Pause(_)
                | Event::Movie(_)
                | Event::End
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    /// The words of the last `show` of this tag, tag first.
    pub image: Vec<String>,
    /// Words after the tag from earlier `show`s since it came on stage, oldest first, each
    /// once and none that `image` has. A runtime that builds a picture from parts (layered
    /// characters) applies them before `image`'s own; one that shows an image by name ignores
    /// them.
    pub earlier: Vec<String>,
    /// Named position (`left`), resolved by the runtime for the current display.
    pub at: Option<String>,
    /// The `transform` that `animate` plays on it.
    pub anim: Option<String>,
    /// What steps have changed of the place and of how it looks there, once they are over.
    pub pose: Pose,
    /// The steps it repeats forever, which start again after a load.
    pub moves: Option<Arc<Moves>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub file: String,
    pub looping: bool,
}

/// What is on stage, as plain data. The runtime rebuilds visuals and music from it after a
/// rollback or load. Positions stay named, so saves are portable across display profiles.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stage {
    /// The background. `show`, `hide` and `animate` with its tag are about it.
    pub scene: Option<Shown>,
    /// In draw order; at most one entry per tag (the image's first word).
    pub shown: Vec<Shown>,
    /// Looping tracks per channel.
    pub tracks: BTreeMap<String, Track>,
    /// Looks say lines gave images that were not on stage (`mila happy "..."` while `mila` is
    /// not shown), per tag, oldest first: what a side image of the speaker shows.
    pub looks: BTreeMap<String, Vec<String>>,
    /// What one-line looks (`mila @ happy "..."`) replaced, put back after the line.
    pub kept: BTreeMap<String, Kept>,
}

/// A speaker's look before one-line looks: as shown on stage, and as remembered off it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    /// The image words and earlier words, if it was on stage.
    pub shown: Option<(Vec<String>, Vec<String>)>,
    pub looks: Option<Vec<String>>,
}

fn strings(v: &Value) -> Vec<String> {
    v.as_list().iter().filter_map(|s| s.as_str().map(str::to_string)).collect()
}

fn list(items: &[String]) -> Value {
    Value::List(items.iter().map(|s| s.as_str().into()).collect())
}

impl Shown {
    /// Takes new words after the tag, from a `show` or a say line. `-word` takes one off, and
    /// with nothing but those the others stay.
    fn change(&mut self, words: Vec<String>) {
        let (off, on) = split_off(words);
        if on.is_empty() && !off.is_empty() {
            let looks = self.image.split_off(1);
            self.image.extend(looks.into_iter().filter(|w| !off.contains(w)));
        } else {
            for word in self.image.drain(1..) {
                // A word asked for again moves to the end: the later one wins.
                self.earlier.retain(|w| *w != word);
                self.earlier.push(word);
            }
            self.earlier.retain(|w| !on.contains(w));
            self.image.extend(on);
        }
        self.earlier.retain(|w| !off.contains(w));
    }

    /// Goes to a place and plays steps from there. They end the ones that repeat.
    fn play(&mut self, at: Option<&String>, moves: Option<&Arc<Moves>>) {
        if at.is_some() || moves.is_some() {
            self.moves = moves.filter(|m| m.times == 0).cloned();
        }
        let mut go = |at: Option<&String>, values: &Pose| {
            if at.is_some() {
                self.at = at.cloned();
                self.pose.retain(|value, _| !PLACE.contains(&value.as_str()));
            }
            self.pose.extend(values.clone());
        };
        go(at, &Pose::new());
        if let Some(end) = moves.map(|m| m.end()) {
            go(end.at.as_ref(), &end.values);
        }
    }

    fn to_value(&self) -> Value {
        Value::map()
            .with("image", list(&self.image))
            .with("earlier", list(&self.earlier))
            .with("at", self.at.clone())
            .with("anim", self.anim.clone())
            .with("pose", Value::Map(self.pose.iter().map(|(n, v)| (n.clone(), (*v).into())).collect()))
            .with("moves", self.moves.as_ref().map(|m| m.to_value()))
    }

    /// Saves from before a field came have none of it.
    fn from_value(v: &Value) -> Shown {
        Shown {
            image: strings(v.get("image")),
            earlier: strings(v.get("earlier")),
            at: v.get("at").as_str().map(str::to_string),
            anim: v.get("anim").as_str().map(str::to_string),
            pose: pose(v.get("pose")),
            moves: Moves::from_value(v.get("moves")).map(Arc::new),
        }
    }
}

/// The words with a `-` (here without it) and the others.
fn split_off(words: Vec<String>) -> (Vec<String>, Vec<String>) {
    let (off, on): (Vec<String>, Vec<String>) = words.into_iter().partition(|w| w.starts_with('-'));
    (off.iter().map(|w| w[1..].to_string()).collect(), on)
}

impl Stage {
    /// What is shown as `tag`, and whether it is the background.
    fn find(&mut self, tag: &str) -> Option<(&mut Shown, bool)> {
        let is = |s: &Shown| s.image[0] == tag;
        match self.scene.as_mut().filter(|s| is(s)) {
            Some(scene) => Some((scene, true)),
            None => Some((self.shown.iter_mut().find(|s| is(s))?, false)),
        }
    }

    pub fn to_value(&self) -> Value {
        let shown = self.shown.iter().map(Shown::to_value).collect::<Vec<_>>();
        let tracks = self
            .tracks
            .iter()
            .map(|(ch, t)| (ch.clone(), Value::map().with("file", t.file.as_str()).with("loop", t.looping)))
            .collect();
        Value::map()
            .with("scene", self.scene.as_ref().map(|s| list(&s.image)))
            .with("background", self.scene.as_ref().map(Shown::to_value))
            .with("shown", Value::List(shown))
            .with("tracks", Value::Map(tracks))
            .with("looks", Value::Map(self.looks.iter().map(|(t, l)| (t.clone(), list(l))).collect()))
            .with(
                "kept",
                Value::Map(
                    self.kept
                        .iter()
                        .map(|(t, k)| {
                            let mut v = Value::map().with("looks", k.looks.as_deref().map(list));
                            if let Some((image, earlier)) = &k.shown {
                                v = v.with("image", list(image)).with("earlier", list(earlier));
                            }
                            (t.clone(), v)
                        })
                        .collect(),
                ),
            )
    }

    pub fn from_value(v: &Value) -> Stage {
        // Saves from before backgrounds moved only have the words.
        let scene = match v.get("background") {
            Value::Nil => Shown { image: strings(v.get("scene")), ..Default::default() },
            background => Shown::from_value(background),
        };
        let scene = Some(scene).filter(|s| !s.image.is_empty());
        let shown =
            v.get("shown").as_list().iter().map(Shown::from_value).filter(|s| !s.image.is_empty()).collect();
        let tracks = match v.get("tracks") {
            Value::Map(m) => m
                .iter()
                .filter_map(|(ch, t)| {
                    let file = t.get("file").as_str()?.to_string();
                    Some((ch.clone(), Track { file, looping: t.get("loop").as_bool().unwrap_or(true) }))
                })
                .collect(),
            _ => BTreeMap::new(),
        };
        // Saves from before looks were kept have none.
        let looks = match v.get("looks") {
            Value::Map(m) => m.iter().map(|(t, l)| (t.clone(), strings(l))).collect(),
            _ => BTreeMap::new(),
        };
        let kept = match v.get("kept") {
            Value::Map(m) => m
                .iter()
                .map(|(t, k)| {
                    let shown = match k.get("image") {
                        Value::Nil => None,
                        image => Some((strings(image), strings(k.get("earlier")))),
                    };
                    let looks = match k.get("looks") {
                        Value::Nil => None,
                        l => Some(strings(l)),
                    };
                    (t.clone(), Kept { shown, looks })
                })
                .collect(),
            _ => BTreeMap::new(),
        };
        Stage { scene, shown, tracks, looks, kept }
    }
}

/// An error while running the story, located in the script when possible.
#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeError {
    pub loc: Option<Loc>,
    pub message: String,
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.loc {
            Some(l) => write!(f, "{}:{}:{}: error: {}", l.file, l.line, l.col, self.message),
            None => write!(f, "error: {}", self.message),
        }
    }
}

impl std::error::Error for RuntimeError {}

fn err(message: impl Into<String>) -> RuntimeError {
    RuntimeError { loc: None, message: message.into() }
}

#[derive(Clone, Debug, PartialEq)]
struct Frame {
    label: String,
    pc: u32,
}

#[derive(Clone, Debug, PartialEq)]
struct Checkpoint {
    frames: Vec<Frame>,
    stage: Stage,
    vars: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    NotStarted,
    Running,
    /// At a blocking op that has been shown; `next` moves past it.
    Waiting,
    /// At a menu; only `choose` moves on.
    Choosing,
    /// At a blocking op restored by rollback or load; `next` shows it again.
    Restored,
    Ended,
}

/// Runs one story. Cheap to create; the program is shared.
pub struct Vm {
    program: Arc<Program>,
    frames: Vec<Frame>,
    stage: Stage,
    state: State,
    history: VecDeque<Checkpoint>,
    redo: Vec<Checkpoint>,
    /// Checkpoints kept for rollback.
    pub max_history: usize,
    /// The language to show text in; `None` is the story's own.
    language: Option<String>,
}

/// Lua truthiness: only nil and false are false.
fn truthy(v: &Value) -> bool {
    !matches!(v, Value::Nil | Value::Bool(false))
}

/// How interpolated values read in dialogue.
fn display(v: &Value) -> String {
    match v {
        Value::Nil => "nil".into(),
        Value::Bool(b) => b.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", *f as i64),
        Value::Float(f) => f.to_string(),
        Value::Str(s) => s.clone(),
        Value::Bytes(_) => "[bytes]".into(),
        Value::List(_) | Value::Map(_) => "[table]".into(),
    }
}

impl Vm {
    pub fn new(program: Arc<Program>) -> Self {
        Self {
            program,
            frames: Vec::new(),
            stage: Stage::default(),
            state: State::NotStarted,
            history: VecDeque::new(),
            redo: Vec::new(),
            max_history: 100,
            language: None,
        }
    }

    pub fn program(&self) -> &Arc<Program> {
        &self.program
    }

    /// Shows text in `language` from the next line on (see [`Vm::reshow`] for the current one).
    pub fn set_language(&mut self, language: Option<String>) {
        self.language = language;
    }

    /// Makes `next` show the line or menu the story waits at again (after a language change).
    /// Returns whether it waits at one.
    pub fn reshow(&mut self) -> bool {
        let waiting = matches!(self.state, State::Waiting | State::Choosing)
            && self.op().is_ok_and(|op| matches!(op, Op::Say(_) | Op::Menu { .. } | Op::Input { .. }));
        if waiting {
            self.state = State::Restored;
        }
        waiting
    }

    /// `parts` as written, or their translation into the current language.
    fn localized<'a>(&'a self, who: Option<&str>, source: &str, parts: &'a [TextPart]) -> &'a [TextPart] {
        let Some(table) = self.language.as_ref().and_then(|l| self.program.translations.get(l)) else {
            return parts;
        };
        let found =
            table.get(&crate::lang_key(who, source)).or_else(|| table.get(&crate::lang_key(None, source)));
        found.map_or(parts, Vec::as_slice)
    }

    /// What is on stage now.
    pub fn stage(&self) -> &Stage {
        &self.stage
    }

    pub fn is_ended(&self) -> bool {
        self.state == State::Ended
    }

    fn chunk(&self, id: ChunkId) -> &Chunk {
        self.program.chunk(id)
    }

    fn host_err(&self, id: ChunkId, message: String) -> RuntimeError {
        let (loc, message) = self.chunk(id).locate(&message);
        RuntimeError { loc: Some(loc), message }
    }

    fn eval(&self, host: &mut dyn Host, id: ChunkId) -> Result<Value, RuntimeError> {
        host.eval(self.chunk(id)).map_err(|e| self.host_err(id, e))
    }

    /// Runs init blocks (first, so defines and defaults can call the helpers they make),
    /// binds defines, applies defaults and enters `label`.
    pub fn start(&mut self, host: &mut dyn Host, label: &str) -> Result<(), RuntimeError> {
        self.run_init(host)?;
        self.bind_defines(host)?;
        self.apply_defaults(host)?;
        if !self.program.labels.contains_key(label) {
            return Err(err(format!("there is no label `{label}` to start at")));
        }
        self.frames = vec![Frame { label: label.to_string(), pc: 0 }];
        self.stage = Stage::default();
        self.history.clear();
        self.redo.clear();
        self.state = State::Running;
        Ok(())
    }

    fn bind_defines(&self, host: &mut dyn Host) -> Result<(), RuntimeError> {
        for (name, id) in &self.program.defines {
            host.define(name, self.chunk(*id)).map_err(|e| self.host_err(*id, e))?;
        }
        Ok(())
    }

    fn run_init(&self, host: &mut dyn Host) -> Result<(), RuntimeError> {
        for id in &self.program.init {
            host.exec(self.chunk(*id)).map_err(|e| self.host_err(*id, e))?;
        }
        Ok(())
    }

    fn apply_defaults(&self, host: &mut dyn Host) -> Result<(), RuntimeError> {
        for (name, id) in &self.program.defaults {
            host.set_default(name, self.chunk(*id)).map_err(|e| self.host_err(*id, e))?;
        }
        Ok(())
    }

    /// The images (`scene` and `show`, as their words) the story may reach within `ops` ops
    /// of where it is, or of the start of `label`: what to preload. Follows jumps, calls,
    /// returns and every side of conditions and menus, nearest first, each image once.
    pub fn upcoming(&self, label: Option<&str>, ops: usize) -> Vec<Vec<String>> {
        let mut queue: VecDeque<(&str, u32, usize)> = match label {
            Some(l) => VecDeque::from([(l, 0, 0)]),
            // The stack below the running label, for its returns.
            None => self
                .frames
                .last()
                .map(|f| (f.label.as_str(), f.pc, self.frames.len() - 1))
                .into_iter()
                .collect(),
        };
        let mut seen = std::collections::HashSet::new();
        let mut images: Vec<Vec<String>> = Vec::new();
        let mut budget = ops;
        while let Some((label, pc, depth)) = queue.pop_front() {
            let Some(code) = self.program.labels.get(label) else { continue };
            let mut pc = pc;
            loop {
                if budget == 0 {
                    return images;
                }
                if !seen.insert((label, pc)) {
                    break;
                }
                budget -= 1;
                let Some(op) = code.ops.get(pc as usize) else { break };
                pc += 1;
                match op {
                    Op::Scene { image, .. } | Op::Show { image, .. } => {
                        // What `show mila -tears` leaves depends on what shows by then.
                        let image: Vec<String> =
                            image.iter().filter(|w| !w.starts_with('-')).cloned().collect();
                        if !image.is_empty() && !images.contains(&image) {
                            images.push(image);
                        }
                    }
                    Op::Goto(t) => pc = *t,
                    Op::JumpIfNot { target, .. } => queue.push_back((label, *target, depth)),
                    Op::Menu { choices, .. } => {
                        queue.extend(choices.iter().map(|c| (label, c.target, depth)));
                        break;
                    }
                    Op::Jump(to) => {
                        queue.push_front((to.as_str(), 0, depth));
                        break;
                    }
                    Op::Call(to) => {
                        // The called label first, then what follows the call.
                        queue.push_front((label, pc, depth));
                        queue.push_front((to.as_str(), 0, 0));
                        break;
                    }
                    Op::Return => {
                        // Back into the label that called the running one.
                        if let Some(f) = depth.checked_sub(1).and_then(|d| self.frames.get(d)) {
                            queue.push_front((f.label.as_str(), f.pc, depth - 1));
                        }
                        break;
                    }
                    _ => {}
                }
            }
        }
        images
    }

    fn op(&self) -> Result<&Op, RuntimeError> {
        let f = self.frames.last().ok_or_else(|| err("the story is not running"))?;
        let code = self
            .program
            .labels
            .get(&f.label)
            .ok_or_else(|| err(format!("label `{}` is missing", f.label)))?;
        code.ops
            .get(f.pc as usize)
            .ok_or_else(|| err(format!("position {} is outside label `{}`", f.pc, f.label)))
    }

    fn text(&self, host: &mut dyn Host, parts: &[TextPart]) -> Result<String, RuntimeError> {
        let mut filled = Vec::with_capacity(parts.len());
        for p in parts {
            filled.push(match p {
                TextPart::Lit(s) => (s.clone(), false),
                TextPart::Expr(id) => (display(&self.eval(host, *id)?), true),
            });
        }
        Ok(host.fill(&filled))
    }

    /// The image tag of a say line's speaker: its `image` option, or the character's name.
    fn speaker_tag(&self, host: &mut dyn Host, who: ChunkId, name: String) -> Result<String, RuntimeError> {
        Ok(self.eval(host, who)?.get("image").as_str().map(str::to_string).unwrap_or(name))
    }

    /// Gives `tag` the looks of a say line (`-look` takes one off). On stage it takes them the
    /// way `show` would, in its place; off stage the stage only remembers them, for a side image.
    fn give_looks(&mut self, tag: &str, looks: Vec<String>) -> Option<Event> {
        if looks.is_empty() {
            return None;
        }
        let Some(existing) = self.stage.shown.iter_mut().find(|s| s.image[0] == tag) else {
            let (off, on) = split_off(looks);
            let kept = self.stage.looks.entry(tag.to_string()).or_default();
            kept.retain(|w| !off.contains(w) && !on.contains(w));
            kept.extend(on);
            return None;
        };
        existing.change(looks);
        Some(Self::look_event(existing))
    }

    /// Shows a character's look as it is now, in its place.
    fn look_event(shown: &Shown) -> Event {
        let (image, earlier) = (shown.image.clone(), shown.earlier.clone());
        Event::Show { image, earlier, at: None, with: None, moves: None, background: false }
    }

    fn line(&self, host: &mut dyn Host, say: &SayOp) -> Result<Line, RuntimeError> {
        let who = match &say.who {
            Some((id, name)) => Some(Speaker { id: name.clone(), data: self.eval(host, *id)? }),
            None => None,
        };
        let speaker = say.who.as_ref().map(|(_, name)| name.as_str());
        Ok(Line { who, text: self.text(host, self.localized(speaker, &say.source, &say.text))? })
    }

    /// Builds the event for the blocking op at the current position.
    fn blocking_event(&self, host: &mut dyn Host) -> Result<Event, RuntimeError> {
        Ok(match self.op()?.clone() {
            Op::Say(s) => Event::Say(self.line(host, &s)?),
            Op::Pause(secs) => Event::Pause(secs),
            Op::Movie(file) => Event::Movie(file),
            Op::Input { var, current, prompt } => {
                let value = match current {
                    Some(id) => match self.eval(host, id)? {
                        Value::Nil => String::new(),
                        v => display(&v),
                    },
                    None => String::new(),
                };
                Event::Input { prompt: self.line(host, &prompt)?, var, value }
            }
            Op::Menu { caption, choices } => {
                let caption = caption.as_ref().map(|c| self.line(host, c)).transpose()?;
                let mut items = Vec::new();
                for (index, c) in choices.iter().enumerate() {
                    let visible = match c.guard {
                        Some(g) => truthy(&self.eval(host, g)?),
                        None => true,
                    };
                    if visible {
                        let parts = self.localized(None, &c.source, &c.text);
                        items.push(MenuItem { index, text: self.text(host, parts)? });
                    }
                }
                if items.is_empty() {
                    let loc = self.position_loc();
                    return Err(RuntimeError {
                        loc,
                        message: "every choice in this menu is hidden by its condition".into(),
                    });
                }
                Event::Menu { caption, items }
            }
            _ => unreachable!("not a blocking op"),
        })
    }

    pub fn position_loc(&self) -> Option<Loc> {
        let f = self.frames.last()?;
        let code = self.program.labels.get(&f.label)?;
        let stmt = *code.op_stmt.get(f.pc as usize)?;
        code.stmts.get(stmt as usize).map(|s| s.loc.clone())
    }

    fn checkpoint(&self, host: &mut dyn Host) -> Result<Checkpoint, RuntimeError> {
        let vars = host.snapshot().map_err(|e| RuntimeError { loc: self.position_loc(), message: e })?;
        Ok(Checkpoint { frames: self.frames.clone(), stage: self.stage.clone(), vars })
    }

    fn record(&mut self, cp: Checkpoint) {
        // Replaying exactly what was rolled back keeps the redo list; anything else drops it.
        if self.redo.last() == Some(&cp) {
            self.redo.pop();
        } else {
            self.redo.clear();
        }
        self.history.push_back(cp);
        while self.history.len() > self.max_history.max(1) {
            self.history.pop_front();
        }
    }

    /// Runs until the next event. After a blocking event, call again to continue (or
    /// [`Vm::choose`] for menus).
    pub fn next(&mut self, host: &mut dyn Host) -> Result<Event, RuntimeError> {
        match self.state {
            State::NotStarted => return Err(err("call `start` before `next`")),
            State::Ended => return Ok(Event::End),
            State::Choosing => {
                return Err(err("waiting for a menu choice or an answer; call `choose` or `answer`"));
            }
            State::Restored => {
                let ev = self.blocking_event(host)?;
                self.state = if ev.decides() { State::Choosing } else { State::Waiting };
                return Ok(ev);
            }
            State::Waiting => {
                self.frames.last_mut().unwrap().pc += 1;
                self.state = State::Running;
            }
            State::Running => {}
        }

        loop {
            let op = self.op()?.clone();
            if op.blocks() {
                let ev = self.blocking_event(host)?;
                let cp = self.checkpoint(host)?;
                self.record(cp);
                self.state = if ev.decides() { State::Choosing } else { State::Waiting };
                return Ok(ev);
            }
            let frame = self.frames.last_mut().unwrap();
            frame.pc += 1;
            match op {
                Op::Exec(id) => {
                    let chunk = self.program.chunk(id).clone();
                    host.exec(&chunk).map_err(|e| self.host_err(id, e))?;
                }
                Op::JumpIfNot { cond, target } => {
                    if !truthy(&self.eval(host, cond)?) {
                        self.frames.last_mut().unwrap().pc = target;
                    }
                }
                Op::Goto(target) => frame.pc = target,
                Op::Jump(label) => *frame = Frame { label, pc: 0 },
                Op::Call(label) => self.frames.push(Frame { label, pc: 0 }),
                Op::Return => {
                    self.frames.pop();
                    if self.frames.is_empty() {
                        self.state = State::Ended;
                        return Ok(Event::End);
                    }
                }
                Op::Look { who, name, looks, temp } => {
                    let tag = self.speaker_tag(host, who, name)?;
                    let mut event = self.give_looks(&tag, looks);
                    // Kept for the `Unlook` after the line. A load resumes at the line's first op,
                    // so the look kept before the save stays.
                    if !temp.is_empty() && !self.stage.kept.contains_key(&tag) {
                        let shown = self.stage.shown.iter().find(|s| s.image[0] == tag);
                        let kept = Kept {
                            shown: shown.map(|s| (s.image.clone(), s.earlier.clone())),
                            looks: self.stage.looks.get(&tag).cloned(),
                        };
                        self.stage.kept.insert(tag.clone(), kept);
                    }
                    if !temp.is_empty() {
                        event = self.give_looks(&tag, temp).or(event);
                    }
                    if let Some(event) = event {
                        return Ok(event);
                    }
                }
                Op::Unlook { who, name } => {
                    let tag = self.speaker_tag(host, who, name)?;
                    if let Some(kept) = self.stage.kept.remove(&tag) {
                        match kept.looks {
                            Some(looks) => self.stage.looks.insert(tag.clone(), looks),
                            None => self.stage.looks.remove(&tag),
                        };
                        let existing = self.stage.shown.iter_mut().find(|s| s.image[0] == tag);
                        if let (Some((image, earlier)), Some(existing)) = (kept.shown, existing) {
                            (existing.image, existing.earlier) = (image, earlier);
                            return Ok(Self::look_event(existing));
                        }
                    }
                }
                Op::Scene { image, at, with, moves } => {
                    let mut scene = Shown { image: image.clone(), ..Default::default() };
                    scene.play(at.as_ref(), moves.as_ref());
                    self.stage.scene = Some(scene).filter(|s| !s.image.is_empty());
                    self.stage.shown.clear();
                    return Ok(Event::Scene { image, at, with, moves });
                }
                Op::Show { mut image, at, with, moves } => {
                    let looks = image.split_off(1);
                    if self.stage.find(&image[0]).is_none() {
                        self.stage.shown.push(Shown { image: image.clone(), ..Default::default() });
                    }
                    // A new look for a shown tag keeps its place unless `at` gives a new one, and
                    // the words shown before, as in Ren'Py (saves and rollback must remember both).
                    let (shown, background) = self.stage.find(&image[0]).expect("shown above");
                    shown.change(looks);
                    shown.play(at.as_ref(), moves.as_ref());
                    let (image, earlier) = (shown.image.clone(), shown.earlier.clone());
                    return Ok(Event::Show { image, earlier, at, with, moves, background });
                }
                Op::Hide { tag, with } => {
                    let background = self.stage.find(&tag).is_some_and(|(_, background)| background);
                    if background {
                        self.stage.scene = None;
                    } else {
                        self.stage.shown.retain(|s| s.image[0] != tag);
                    }
                    return Ok(Event::Hide { tag, with, background });
                }
                Op::Animate { tag, transform } => {
                    let mut background = false;
                    if let Some((shown, behind)) = self.stage.find(&tag) {
                        shown.anim.clone_from(&transform);
                        background = behind;
                    }
                    return Ok(Event::Animate { tag, transform, background });
                }
                Op::With(t) => return Ok(Event::With(t)),
                Op::Play { channel, file, fade, looping } => {
                    let looping = looping.unwrap_or(channel == "music");
                    if looping {
                        self.stage.tracks.insert(channel.clone(), Track { file: file.clone(), looping });
                    } else {
                        self.stage.tracks.remove(&channel);
                    }
                    return Ok(Event::Play { channel, file, fade, looping });
                }
                Op::Stop { channel, fade } => {
                    self.stage.tracks.remove(&channel);
                    return Ok(Event::Stop { channel, fade });
                }
                Op::Say(_) | Op::Menu { .. } | Op::Pause(_) | Op::Movie(_) | Op::Input { .. } => {
                    unreachable!("handled above")
                }
            }
        }
    }

    /// Picks menu item `index` (a [`MenuItem::index`]).
    pub fn choose(&mut self, host: &mut dyn Host, index: usize) -> Result<(), RuntimeError> {
        if self.state != State::Choosing {
            return Err(err("there is no menu to choose from"));
        }
        let Op::Menu { choices, .. } = self.op()?.clone() else {
            return Err(err("there is no menu to choose from"));
        };
        let choice = choices.get(index).ok_or_else(|| err(format!("menu has no choice {index}")))?;
        if let Some(g) = choice.guard
            && !truthy(&self.eval(host, g)?)
        {
            return Err(err(format!("choice {index} is hidden by its condition")));
        }
        self.frames.last_mut().unwrap().pc = choice.target;
        self.state = State::Running;
        Ok(())
    }

    /// Answers an `input` with what the player typed.
    pub fn answer(&mut self, host: &mut dyn Host, text: &str) -> Result<(), RuntimeError> {
        let Op::Input { var, .. } = self.op()?.clone() else {
            return Err(err("the story is not asking for input"));
        };
        if self.state != State::Choosing {
            return Err(err("the story is not asking for input"));
        }
        if let Some(var) = var {
            host.set(&var, Value::Str(text.to_string()))
                .map_err(|message| RuntimeError { loc: self.position_loc(), message })?;
        }
        self.frames.last_mut().unwrap().pc += 1;
        self.state = State::Running;
        Ok(())
    }

    fn restore(&mut self, host: &mut dyn Host, cp: &Checkpoint) -> Result<(), RuntimeError> {
        host.restore(&cp.vars).map_err(|e| err(format!("restoring story variables: {e}")))?;
        self.frames = cp.frames.clone();
        self.stage = cp.stage.clone();
        self.state = State::Restored;
        Ok(())
    }

    /// Steps back to the previous line or menu. Returns false at the start of history.
    /// The runtime should rebuild visuals from [`Vm::stage`], then call [`Vm::next`].
    pub fn rollback(&mut self, host: &mut dyn Host) -> Result<bool, RuntimeError> {
        if self.history.len() < 2 || !matches!(self.state, State::Waiting | State::Choosing | State::Restored)
        {
            return Ok(false);
        }
        let current = self.history.pop_back().unwrap();
        self.redo.push(current);
        let previous = self.history.back().unwrap().clone();
        self.restore(host, &previous)?;
        Ok(true)
    }

    /// Undoes a rollback. Returns false when there is nothing to redo.
    pub fn roll_forward(&mut self, host: &mut dyn Host) -> Result<bool, RuntimeError> {
        let Some(cp) = self.redo.pop() else { return Ok(false) };
        self.restore(host, &cp)?;
        self.history.push_back(cp);
        Ok(true)
    }

    pub fn can_roll_forward(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Whether [`Vm::rollback`] would move.
    pub fn can_rollback(&self) -> bool {
        self.history.len() >= 2 && matches!(self.state, State::Waiting | State::Choosing | State::Restored)
    }

    /// Forgets the history, so the player cannot roll back past this point (e.g. after a
    /// minigame result). The current line stays.
    pub fn block_rollback(&mut self) {
        let keep = matches!(self.state, State::Waiting | State::Choosing | State::Restored);
        let last = if keep { self.history.pop_back() } else { None };
        self.history.clear();
        self.history.extend(last);
        self.redo.clear();
    }

    /// Identifies the line or menu the story is at, the same way across sessions and script
    /// edits that keep its text (label plus the statement hash). For "seen" tracking.
    pub fn line_key(&self) -> Option<u64> {
        let f = self.frames.last()?;
        let code = self.program.labels.get(&f.label)?;
        let stmt = *code.op_stmt.get(f.pc as usize)?;
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in f.label.bytes().chain(code.stmts.get(stmt as usize)?.key.to_le_bytes()) {
            h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
        }
        Some(h)
    }

    /// The current position, stage and variables as plain data. Only valid while waiting
    /// for the player (where saves happen).
    pub fn save(&self) -> Result<Value, RuntimeError> {
        let cp = self
            .history
            .back()
            .filter(|_| matches!(self.state, State::Waiting | State::Choosing | State::Restored))
            .ok_or_else(|| err("saving is only possible while the story waits for the player"))?;
        let top = cp.frames.len() - 1;
        let frames = cp
            .frames
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let code = &self.program.labels[&f.label];
                // Lower frames point just past their `call`.
                let after = i != top;
                let op = if after { f.pc - 1 } else { f.pc };
                let stmt = code.op_stmt[op as usize];
                Value::map()
                    .with("label", f.label.as_str())
                    .with("stmt", stmt)
                    .with("hash", format!("{:016x}", code.stmts[stmt as usize].hash))
                    .with("count", code.stmts.len() as i64)
                    .with("after", after)
            })
            .collect::<Vec<_>>();
        Ok(Value::map()
            .with("frames", Value::List(frames))
            .with("stage", cp.stage.to_value())
            .with("vars", cp.vars.clone()))
    }

    /// Restores a [`Vm::save`] made with this or an earlier version of the script. Returns
    /// warnings when positions had to move because the script changed.
    pub fn load(&mut self, host: &mut dyn Host, save: &Value) -> Result<Vec<String>, RuntimeError> {
        let mut warnings = Vec::new();
        let mut frames = Vec::new();
        let saved = save.get("frames").as_list();
        if saved.is_empty() {
            return Err(err("the save has no story position"));
        }
        for (i, f) in saved.iter().enumerate() {
            let label = f.get("label").as_str().unwrap_or_default().to_string();
            let Some(code) = self.program.labels.get(&label) else {
                return Err(err(format!("the save is in label `{label}`, which no longer exists")));
            };
            let stmt = f.get("stmt").as_int().unwrap_or(0).max(0) as usize;
            let hash = f.get("hash").as_str().and_then(|h| u64::from_str_radix(h, 16).ok());
            let after = f.get("after").as_bool().unwrap_or(i + 1 < saved.len());
            let found = match hash {
                Some(h) if code.stmts.get(stmt).is_some_and(|s| s.hash == h) => Some(stmt),
                Some(h) => code
                    .stmts
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| s.hash == h)
                    .map(|(j, _)| j)
                    .min_by_key(|j| j.abs_diff(stmt)),
                None => None,
            };
            let pc = match found {
                Some(s) => {
                    if s != stmt {
                        warnings
                            .push(format!("`{label}`: the saved line moved (statement {stmt} is now {s})"));
                    }
                    code.stmts[s].first_op + after as u32
                }
                // The label has as many statements as before: the saved line was edited in
                // place (a typo fixed, a live reload), so stay on it.
                None if f.get("count").as_int() == Some(code.stmts.len() as i64)
                    && stmt < code.stmts.len() =>
                {
                    warnings.push(format!("`{label}`: the saved line changed; resuming at its new version"));
                    code.stmts[stmt].first_op + after as u32
                }
                None => {
                    warnings.push(format!(
                        "`{label}`: the saved line was changed or removed; resuming at the start of the label"
                    ));
                    0
                }
            };
            frames.push(Frame { label, pc });
        }

        // A save loaded before the story ever started (from a main menu, or into a reloaded
        // script) needs what `start` would have bound.
        let fresh = self.state == State::NotStarted;
        if fresh {
            self.run_init(host)?;
            self.bind_defines(host)?;
        }
        host.restore(save.get("vars")).map_err(|e| err(format!("restoring story variables: {e}")))?;
        // Defaults added in a game update fill in for old saves.
        self.apply_defaults(host)?;
        self.frames = frames;
        self.stage = Stage::from_value(save.get("stage"));
        self.history.clear();
        self.redo.clear();
        // Positions that no longer sit on a blocking op run forward to the next one.
        self.state = if self.op()?.blocks() { State::Restored } else { State::Running };
        if self.state == State::Restored {
            let cp = self.checkpoint(host)?;
            self.history.push_back(cp);
        }
        Ok(warnings)
    }
}

#[cfg(test)]
mod animate_tests {
    use super::*;
    use crate::compile;

    struct NoHost;
    impl Host for NoHost {
        fn define(&mut self, _: &str, _: &Chunk) -> Result<(), String> {
            Ok(())
        }
        fn set_default(&mut self, _: &str, _: &Chunk) -> Result<(), String> {
            Ok(())
        }
        fn eval(&mut self, _: &Chunk) -> Result<Value, String> {
            Ok(Value::Nil)
        }
        fn exec(&mut self, _: &Chunk) -> Result<(), String> {
            Ok(())
        }
        fn snapshot(&mut self) -> Result<Value, String> {
            Ok(Value::Nil)
        }
        fn restore(&mut self, _: &Value) -> Result<(), String> {
            Ok(())
        }
        fn set(&mut self, _: &str, _: Value) -> Result<(), String> {
            Ok(())
        }
    }

    const STORY: &str = "transform bob:\n    y -20 x 5 over 0.5 out_quad\n    pause 1\n    y 0 over 0.5\n    repeat\n\ntransform pop:\n    scale 1.2\n\nlabel start:\n    show mila\n    animate mila bob\n    \"One.\"\n    animate mila\n    \"Two.\"\n";

    #[test]
    fn stages_remember_what_plays() {
        let program = compile(&[("s.kulisa", STORY)]).unwrap_or_else(|e| panic!("{e}"));
        let mut vm = Vm::new(Arc::new(program));
        let mut host = NoHost;
        vm.start(&mut host, "start").unwrap();
        assert!(matches!(vm.next(&mut host).unwrap(), Event::Show { .. }));
        let event = vm.next(&mut host).unwrap();
        let animate = |transform| Event::Animate { tag: "mila".into(), transform, background: false };
        assert_eq!(event, animate(Some("bob".into())));
        assert!(matches!(vm.next(&mut host).unwrap(), Event::Say(_)));
        assert_eq!(vm.stage().shown[0].anim.as_deref(), Some("bob"));
        // Through a save, and saves from before animation have none.
        let saved = vm.stage().to_value();
        assert_eq!(Stage::from_value(&saved).shown[0].anim.as_deref(), Some("bob"));
        let old = Value::map()
            .with("shown", Value::List(vec![Value::map().with("image", Value::List(vec!["a".into()]))]));
        assert_eq!(Stage::from_value(&old).shown[0].anim, None);

        assert_eq!(vm.next(&mut host).unwrap(), animate(None));
        assert!(matches!(vm.next(&mut host).unwrap(), Event::Say(_)));
        assert_eq!(vm.stage().shown[0].anim, None);
    }

    #[test]
    fn errors_name_the_line() {
        let check = |src: &str, want: &str| {
            let e = compile(&[("s.kulisa", src)]).unwrap_err().to_string();
            assert!(e.contains(want), "{src}\n{e}");
        };
        check("transform a:\n    y 1\n    repeat\n    y 2\n", "must be the last line");
        check("transform a:\n\nlabel b:\n    pass\n", "expected an indented block");
        check("transform a:\n    y 1\ntransform a:\n    y 2\n", "already defined");
        check("transform bob:\n    y 1\nlabel s:\n    animate m bbo\n", "did you mean `bob`");
        check("label s:\n    animate m nope\n", "unknown transform `nope`");
        check("label s:\n    transform a:\n        y 1\n", "top level");
        check(
            "transform hop:\n    at left\nlabel s:\n    animate m hop\n",
            "s.kulisa:4:15: error: `animate` moves m from where it stands, and `hop` goes to a place; use `show m at hop`",
        );
        check(
            "transform a:\n    y 1\n    repeat\nlabel s:\n    show m at a:\n        x 1\n",
            "s.kulisa:5:15: error: `a` ends with `repeat`, so there can be no lines below it here",
        );
        check(
            "transform hop:\n    y 1 over 1\nlabel s:\n    show m:\n        at hop over 1\n",
            "s.kulisa:5:12: error: `hop` moves, and a step can only go to a place, or to a `transform` that sets values at once",
        );
        check("transform a:\n    at b\ntransform b:\n    at a\n", "s.kulisa:1:1: error: `a` goes to itself");
        check("label s:\n    show m:\n    \"Hi.\"\n", "expected an indented block after `show m:`");
        check("label s:\n    show m: x 1\n", "expected the movement on the lines below the `:`");
        check("label s:\n    scene at left\n", "expected an image after `scene`");
        check("label s:\n    scene:\n        x 1\n", "expected an image after `scene`");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile;

    /// A tiny stand-in for Luau: integers, strings, booleans, `x = n`, `x += n`,
    /// `x > n`/`x < n`/`x == n`, and `Character("Name")`.
    #[derive(Default)]
    struct Fake {
        consts: BTreeMap<String, Value>,
        vars: BTreeMap<String, Value>,
    }

    impl Fake {
        fn value(&self, src: &str) -> Value {
            let src = src.trim();
            if let Some(name) = src.strip_prefix("Character(\"").and_then(|s| s.strip_suffix("\")")) {
                return Value::map().with("name", name);
            }
            // `Character("Name", { image = "tag" })`
            if let Some((name, image)) = src
                .strip_prefix("Character(\"")
                .and_then(|s| s.split_once("\", { image = \""))
                .and_then(|(n, rest)| Some((n, rest.strip_suffix("\" })")?)))
            {
                return Value::map().with("name", name).with("image", image);
            }
            if let Ok(i) = src.parse::<i64>() {
                return Value::Int(i);
            }
            if let Some(s) = src.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                return s.into();
            }
            match src {
                "true" => true.into(),
                "false" => false.into(),
                _ => self.vars.get(src).or(self.consts.get(src)).cloned().unwrap_or_default(),
            }
        }
    }

    impl Host for Fake {
        fn define(&mut self, name: &str, chunk: &Chunk) -> Result<(), String> {
            let v = self.value(&chunk.source);
            self.consts.insert(name.into(), v);
            Ok(())
        }
        fn set_default(&mut self, name: &str, chunk: &Chunk) -> Result<(), String> {
            if !self.vars.contains_key(name) {
                let v = self.value(&chunk.source);
                self.vars.insert(name.into(), v);
            }
            Ok(())
        }
        fn eval(&mut self, chunk: &Chunk) -> Result<Value, String> {
            let s = &chunk.source;
            for (op, f) in [
                (" > ", (|a, b| a > b) as fn(i64, i64) -> bool),
                (" < ", |a, b| a < b),
                (" == ", |a, b| a == b),
            ] {
                if let Some((a, b)) = s.split_once(op) {
                    let (a, b) = (self.value(a).as_int().unwrap_or(0), self.value(b).as_int().unwrap_or(0));
                    return Ok(f(a, b).into());
                }
            }
            if s == "boom" {
                return Err("attempt to call a nil value".into());
            }
            Ok(self.value(s))
        }
        fn exec(&mut self, chunk: &Chunk) -> Result<(), String> {
            let s = chunk.source.as_str();
            if let Some((name, n)) = s.split_once("+=") {
                let cur = self.value(name).as_int().unwrap_or(0);
                self.vars.insert(name.trim().into(), Value::Int(cur + self.value(n).as_int().unwrap_or(0)));
            } else if let Some((name, v)) = s.split_once('=') {
                let v = self.value(v);
                self.vars.insert(name.trim().into(), v);
            }
            Ok(())
        }
        fn set(&mut self, name: &str, value: Value) -> Result<(), String> {
            self.vars.insert(name.into(), value);
            Ok(())
        }
        fn snapshot(&mut self) -> Result<Value, String> {
            Ok(Value::Map(self.vars.clone()))
        }
        fn restore(&mut self, vars: &Value) -> Result<(), String> {
            self.vars = match vars {
                Value::Map(m) => m.clone(),
                _ => BTreeMap::new(),
            };
            Ok(())
        }
    }

    fn vm(src: &str) -> (Vm, Fake) {
        let program = compile(&[("t.kulisa", src)]).unwrap_or_else(|e| panic!("{e}"));
        let (mut vm, mut host) = (Vm::new(Arc::new(program)), Fake::default());
        vm.start(&mut host, "start").unwrap();
        (vm, host)
    }

    /// Text of the next blocking event, skipping stage events.
    fn next_line(vm: &mut Vm, host: &mut Fake) -> String {
        loop {
            match vm.next(host).unwrap() {
                Event::Say(l) => return l.text,
                Event::Menu { items, .. } => {
                    return format!(
                        "menu:{}",
                        items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>().join("|")
                    );
                }
                Event::Pause(_) => return "pause".into(),
                Event::End => return "end".into(),
                _ => {}
            }
        }
    }

    const STORY: &str = r#"define m = Character("Mila")
default trust = 0

label start:
    scene cafe
    show mila smile at left
    m "One."
    $ trust += 1
    m "Two, trust [trust]."
    menu:
        "Choose:"
        "Kind":
            $ trust += 1
        "Secret" if trust > 5:
            "never"
        "Leave":
            jump leave
    if trust > 1:
        "Warm."
    else:
        "Cold."
    call aside
    "Back."
    return

label aside:
    "Aside."

label leave:
    play music "rain.ogg"
    "Gone."
"#;

    #[test]
    fn runs_lines_menus_ifs_and_calls() {
        let (mut vm, mut h) = vm(STORY);
        let cafe = Event::Scene { image: vec!["cafe".into()], at: None, with: None, moves: None };
        assert_eq!(vm.next(&mut h).unwrap(), cafe);
        assert!(matches!(vm.next(&mut h).unwrap(), Event::Show { .. }));
        let Event::Say(l) = vm.next(&mut h).unwrap() else { panic!() };
        assert_eq!(l.text, "One.");
        assert_eq!(l.who.unwrap().data.get("name").as_str(), Some("Mila"));
        assert_eq!(next_line(&mut vm, &mut h), "Two, trust 1.");
        assert_eq!(next_line(&mut vm, &mut h), "menu:Kind|Leave", "guarded choice is hidden");
        assert!(vm.next(&mut h).is_err(), "must choose first");
        vm.choose(&mut h, 0).unwrap();
        assert_eq!(next_line(&mut vm, &mut h), "Warm.");
        assert_eq!(next_line(&mut vm, &mut h), "Aside.");
        assert_eq!(next_line(&mut vm, &mut h), "Back.");
        assert_eq!(next_line(&mut vm, &mut h), "end");
        assert!(vm.is_ended());
        assert_eq!(
            vm.stage().shown,
            vec![Shown {
                image: vec!["mila".into(), "smile".into()],
                at: Some("left".into()),
                ..Default::default()
            }]
        );
    }

    #[test]
    fn rolls_back_and_forward() {
        let (mut vm, mut h) = vm(STORY);
        assert_eq!(next_line(&mut vm, &mut h), "One.");
        assert_eq!(next_line(&mut vm, &mut h), "Two, trust 1.");
        assert!(vm.rollback(&mut h).unwrap());
        assert_eq!(h.vars["trust"], Value::Int(0), "variables roll back");
        assert_eq!(next_line(&mut vm, &mut h), "One.");
        assert!(!vm.rollback(&mut h).unwrap(), "nothing before the first line");
        assert!(vm.roll_forward(&mut h).unwrap());
        assert_eq!(next_line(&mut vm, &mut h), "Two, trust 1.");
        assert_eq!(h.vars["trust"], Value::Int(1));

        // Rolling back over a menu and choosing differently takes the other path.
        assert_eq!(next_line(&mut vm, &mut h), "menu:Kind|Leave");
        vm.choose(&mut h, 0).unwrap();
        assert_eq!(next_line(&mut vm, &mut h), "Warm.");
        assert!(vm.rollback(&mut h).unwrap());
        assert_eq!(next_line(&mut vm, &mut h), "menu:Kind|Leave");
        vm.choose(&mut h, 2).unwrap();
        assert_eq!(next_line(&mut vm, &mut h), "Gone.");
        assert!(!vm.can_roll_forward(), "a different path drops the redo list");
        assert_eq!(vm.stage().tracks["music"].file, "rain.ogg");
    }

    #[test]
    fn replaying_the_same_path_keeps_redo() {
        let (mut vm, mut h) = vm(STORY);
        next_line(&mut vm, &mut h);
        next_line(&mut vm, &mut h);
        next_line(&mut vm, &mut h); // menu
        vm.rollback(&mut h).unwrap();
        vm.rollback(&mut h).unwrap();
        assert_eq!(next_line(&mut vm, &mut h), "One.");
        assert_eq!(next_line(&mut vm, &mut h), "Two, trust 1.");
        assert!(vm.can_roll_forward(), "still on the recorded path");
    }

    #[test]
    fn line_keys_and_blocked_rollback() {
        let (mut vm, mut h) = vm(STORY);
        assert_eq!(next_line(&mut vm, &mut h), "One.");
        let one = vm.line_key().unwrap();
        assert!(!vm.can_rollback());
        assert_eq!(next_line(&mut vm, &mut h), "Two, trust 1.");
        assert_ne!(vm.line_key(), Some(one));
        assert!(vm.can_rollback());
        vm.rollback(&mut h).unwrap();
        assert_eq!(vm.line_key(), Some(one), "the same line has the same key");
        assert_eq!(next_line(&mut vm, &mut h), "One.");
        assert_eq!(next_line(&mut vm, &mut h), "Two, trust 1.");
        assert_eq!(next_line(&mut vm, &mut h), "menu:Kind|Leave");
        vm.block_rollback();
        assert!(!vm.can_rollback() && !vm.rollback(&mut h).unwrap());
        vm.choose(&mut h, 0).unwrap();
        assert_eq!(next_line(&mut vm, &mut h), "Warm.");
        assert!(vm.rollback(&mut h).unwrap(), "back to the menu, but no further");
        assert!(!vm.can_rollback());
        // Keys survive recompiling an edited script.
        let edited = STORY.replace(
            "    scene cafe
",
            "    scene cafe
    \"New line.\"
",
        );
        let (mut vm2, mut h2) = super::tests::vm(&edited);
        assert_eq!(next_line(&mut vm2, &mut h2), "New line.");
        assert_eq!(next_line(&mut vm2, &mut h2), "One.");
        assert_eq!(vm2.line_key(), Some(one));
    }

    #[test]
    fn menus_in_one_label_have_their_own_keys() {
        let story = "label start:\n    menu:\n        \"Tea\":\n            pass\n        \"Coffee\":\n            pass\n    menu:\n        \"Left\":\n            pass\n        \"Right\":\n            pass\n";
        let (mut vm, mut h) = vm(story);
        assert_eq!(next_line(&mut vm, &mut h), "menu:Tea|Coffee");
        let first = vm.line_key().unwrap();
        vm.choose(&mut h, 0).unwrap();
        assert_eq!(next_line(&mut vm, &mut h), "menu:Left|Right");
        assert_ne!(vm.line_key(), Some(first), "chosen choices of one menu are not the other's");
    }

    #[test]
    fn history_is_bounded() {
        let src = "label start:\n    \"a\"\n    \"b\"\n    \"c\"\n    \"d\"\n";
        let (mut vm, mut h) = vm(src);
        vm.max_history = 2;
        for _ in 0..4 {
            next_line(&mut vm, &mut h);
        }
        assert!(vm.rollback(&mut h).unwrap());
        assert!(!vm.rollback(&mut h).unwrap());
    }

    #[test]
    fn pass_does_nothing() {
        let (mut vm, mut h) = vm(
            "label start:\n    if true:\n        pass\n    \"Hi.\"\n    call empty\n    \"Back.\"\nlabel empty:\n    pass\n",
        );
        assert_eq!(next_line(&mut vm, &mut h), "Hi.");
        assert_eq!(next_line(&mut vm, &mut h), "Back.");
    }

    #[test]
    fn loading_into_an_unstarted_story_binds_defines() {
        let src = "define m = Character(\"Mila\")\nlabel start:\n    m \"Hi.\"\n    m \"Again.\"\n";
        let (mut vm1, mut h1) = vm(src);
        next_line(&mut vm1, &mut h1);
        let save = vm1.save().unwrap();
        // A main menu loads the save without starting the story first.
        let program = compile(&[("t.kulisa", src)]).unwrap();
        let (mut vm2, mut h2) = (Vm::new(Arc::new(program)), Fake::default());
        vm2.load(&mut h2, &save).unwrap();
        let Event::Say(l) = vm2.next(&mut h2).unwrap() else { panic!("expected a line") };
        assert_eq!(l.who.unwrap().data.get("name").as_str(), Some("Mila"));
    }

    #[test]
    fn input_asks_and_stores_the_answer() {
        let src = "default name = \"Lydia\"\n\nlabel start:\n    \"Hello.\"\n    input name \"Your name, [name]?\"\n    \"Hi, [name].\"\n    input \"Anything else?\"\n    \"Bye.\"\n";
        let (mut vm, mut h) = vm(src);
        let asked = |vm: &mut Vm, h: &mut Fake| loop {
            match vm.next(h).unwrap() {
                Event::Input { prompt, var, value } => return (prompt.text, var, value),
                Event::Say(_) => {}
                e => panic!("{e:?}"),
            }
        };
        assert_eq!(next_line(&mut vm, &mut h), "Hello.");
        let (prompt, var, value) = asked(&mut vm, &mut h);
        assert_eq!(
            (prompt.as_str(), var.as_deref(), value.as_str()),
            ("Your name, Lydia?", Some("name"), "Lydia")
        );
        assert!(vm.next(&mut h).is_err(), "waits for the answer");
        assert!(vm.choose(&mut h, 0).is_err(), "not a menu");
        // Saved at the prompt, a load asks again.
        let save = vm.save().unwrap();
        vm.answer(&mut h, "Sam").unwrap();
        assert_eq!(h.vars["name"], Value::Str("Sam".into()));
        assert_eq!(next_line(&mut vm, &mut h), "Hi, Sam.");
        // Rolling back returns to the prompt with the old value.
        assert!(vm.rollback(&mut h).unwrap());
        let (_, _, value) = asked(&mut vm, &mut h);
        assert_eq!(value, "Lydia");
        vm.answer(&mut h, "Alex").unwrap();
        assert_eq!(next_line(&mut vm, &mut h), "Hi, Alex.");
        assert!(!vm.can_roll_forward(), "a different answer drops what was rolled back");
        // Without a variable the answer goes nowhere.
        asked(&mut vm, &mut h);
        vm.answer(&mut h, "no").unwrap();
        assert_eq!(next_line(&mut vm, &mut h), "Bye.");
        assert!(vm.answer(&mut h, "late").is_err());

        let (mut vm2, mut h2) = super::tests::vm(src);
        vm2.load(&mut h2, &save).unwrap();
        assert_eq!(asked(&mut vm2, &mut h2).2, "Lydia");
    }

    #[test]
    fn saves_and_loads_mid_call() {
        let (mut vm1, mut h1) = vm(STORY);
        for _ in 0..3 {
            next_line(&mut vm1, &mut h1);
        }
        vm1.choose(&mut h1, 0).unwrap();
        next_line(&mut vm1, &mut h1); // Warm.
        assert_eq!(next_line(&mut vm1, &mut h1), "Aside.");
        let save = vm1.save().unwrap();
        let bytes = save.to_bytes();

        let (mut vm2, mut h2) = vm(STORY);
        let save = Value::decode(&mut bytes.as_slice()).unwrap();
        assert!(vm2.load(&mut h2, &save).unwrap().is_empty());
        assert_eq!(h2.vars["trust"], Value::Int(2));
        assert_eq!(vm2.stage().scene.as_ref().unwrap().image, ["cafe"]);
        assert_eq!(next_line(&mut vm2, &mut h2), "Aside.", "shows the saved line again");
        assert_eq!(next_line(&mut vm2, &mut h2), "Back.", "returns into the caller");
    }

    #[test]
    fn saves_survive_script_edits() {
        let v1 = "default a = 1\nlabel start:\n    \"One.\"\n    \"Two.\"\n    \"Three.\"\n";
        let (mut vm1, mut h1) = vm(v1);
        next_line(&mut vm1, &mut h1);
        assert_eq!(next_line(&mut vm1, &mut h1), "Two.");
        let save = vm1.save().unwrap();

        // Lines inserted above: the save follows its line. A new default fills in.
        let v2 = "default a = 1\ndefault b = 7\nlabel start:\n    \"Intro.\"\n    \"One.\"\n    \"Two.\"\n    \"Three.\"\n";
        let (mut vm2, mut h2) = vm(v2);
        let warnings = vm2.load(&mut h2, &save).unwrap();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(next_line(&mut vm2, &mut h2), "Two.");
        assert_eq!(h2.vars["b"], Value::Int(7));

        // The saved line itself was rewritten: resume at the label start.
        let v3 = "label start:\n    \"One.\"\n    \"Two, edited.\"\n";
        let (mut vm3, mut h3) = vm(v3);
        let warnings = vm3.load(&mut h3, &save).unwrap();
        assert!(warnings[0].contains("start of the label"), "{warnings:?}");
        assert_eq!(next_line(&mut vm3, &mut h3), "One.");

        // Rewritten in place (the label kept its statement count): stay on that line.
        let v5 = "default a = 1\nlabel start:\n    \"One.\"\n    \"Two, fixed.\"\n    \"Three.\"\n";
        let (mut vm5, mut h5) = vm(v5);
        let warnings = vm5.load(&mut h5, &save).unwrap();
        assert!(warnings[0].contains("resuming at its new version"), "{warnings:?}");
        assert_eq!(next_line(&mut vm5, &mut h5), "Two, fixed.");

        let v4 = "label other:\n    \"x\"\nlabel start:\n    \"y\"\n";
        let mut bad = save.clone();
        bad = bad.with("frames", Value::List(vec![Value::map().with("label", "gone")]));
        let (mut vm4, mut h4) = vm(v4);
        assert!(vm4.load(&mut h4, &bad).unwrap_err().message.contains("no longer exists"));
    }

    #[test]
    fn host_errors_point_into_the_script() {
        let (mut vm, mut h) = vm("label start:\n    \"Hi [boom]\"\n");
        let e = vm.next(&mut h).unwrap_err();
        assert_eq!(e.to_string(), "t.kulisa:2:5: error: attempt to call a nil value");
    }

    #[test]
    fn stage_tracks_scene_shows_and_music() {
        let src = "label start:\n    show a x\n    show b at right\n    show a y at left\n    show a z\n    hide b\n    play music \"m.ogg\"\n    play sound \"click.wav\"\n    \"!\"\n    scene bg\n    stop music\n    \"done\"\n";
        let (mut vm, mut h) = vm(src);
        assert_eq!(next_line(&mut vm, &mut h), "!");
        let st = vm.stage().clone();
        // `show a z` (no `at`) changed the look and kept the place.
        assert_eq!(
            st.shown,
            vec![Shown {
                image: vec!["a".into(), "z".into()],
                earlier: vec!["x".into(), "y".into()],
                at: Some("left".into()),
                ..Default::default()
            }]
        );
        assert_eq!(st.tracks.len(), 1, "one-shot sounds are not stage state");
        assert_eq!(Stage::from_value(&st.to_value()), st);
        assert_eq!(next_line(&mut vm, &mut h), "done");
        assert!(vm.stage().shown.is_empty() && vm.stage().tracks.is_empty());
    }

    #[test]
    fn steps_leave_a_pose_that_stays() {
        let src = "transform sway:\n    x 9 over 1\n    x 0 over 1\n    repeat\n\ntransform twoleft:\n    pos_x 0.3 scale 0.5\n\nlabel start:\n    show a at left:\n        y -20 opacity 0\n        y 0 over 1, opacity 1 over 2\n    \"1\"\n    show a happy at right:\n        pos_x 0.7 over 1\n    \"2\"\n    show a sad at sway\n    \"3\"\n    show a calm\n    \"4\"\n    show a at center\n    \"5\"\n    show a at twoleft:\n        at left pos_y 0.5 over 1\n    \"6\"\n    hide a\n    show a\n    \"7\"\n";
        let (mut vm, mut h) = vm(src);
        let pose = |vm: &Vm| {
            let a = &vm.stage().shown[0];
            let values: Vec<String> = a.pose.iter().map(|(name, v)| format!("{name} {v}")).collect();
            (a.at.clone().unwrap_or_default(), values.join(" "), a.moves.is_some())
        };
        let is = |at: &str, values: &str, loops: bool| (at.to_string(), values.to_string(), loops);

        let Event::Show { at, moves, background, .. } = vm.next(&mut h).unwrap() else { panic!() };
        assert_eq!((at.as_deref(), moves.unwrap().steps.len(), background), (Some("left"), 2, false));
        assert_eq!(next_line(&mut vm, &mut h), "1");
        assert_eq!(pose(&vm), is("left", "opacity 1 y 0", false));
        assert_eq!(next_line(&mut vm, &mut h), "2");
        assert_eq!(pose(&vm), is("right", "opacity 1 pos_x 0.7 y 0", false));
        // Steps that repeat play again after a load, and a plain new look leaves them.
        assert_eq!(next_line(&mut vm, &mut h), "3");
        assert_eq!(pose(&vm), is("right", "opacity 1 pos_x 0.7 x 0 y 0", true));
        assert_eq!(next_line(&mut vm, &mut h), "4");
        assert_eq!(pose(&vm), is("right", "opacity 1 pos_x 0.7 x 0 y 0", true));
        let save = vm.save().unwrap();
        // A new place ends them, and what earlier steps changed of the old place.
        assert_eq!(next_line(&mut vm, &mut h), "5");
        assert_eq!(pose(&vm), is("center", "opacity 1 x 0 y 0", false));
        assert!(vm.rollback(&mut h).unwrap());
        assert_eq!(pose(&vm), is("right", "opacity 1 pos_x 0.7 x 0 y 0", true));
        assert_eq!(next_line(&mut vm, &mut h), "4");
        assert_eq!(next_line(&mut vm, &mut h), "5");
        // A transform's steps come before the lines below; a place in them counts like `at`.
        assert_eq!(next_line(&mut vm, &mut h), "6");
        assert_eq!(pose(&vm), is("left", "opacity 1 pos_y 0.5 scale_x 0.5 scale_y 0.5 x 0 y 0", false));
        assert_eq!(next_line(&mut vm, &mut h), "7");
        assert_eq!(pose(&vm), is("", "", false));

        let (mut loaded, mut h2) = super::tests::vm(src);
        loaded.load(&mut h2, &save).unwrap();
        assert_eq!(pose(&loaded), is("right", "opacity 1 pos_x 0.7 x 0 y 0", true));
        let sway = &loaded.program().transforms["sway"].moves;
        assert_eq!(loaded.stage().shown[0].moves.as_ref(), Some(sway));
    }

    #[test]
    fn steps_go_to_places_of_the_story() {
        let src = "transform far:\n    at window scale 0.5\n\ntransform window:\n    pos_x 0.7 opacity 1\n\nlabel start:\n    show a at left:\n        at window y 5 over 1, opacity 0 over 2\n    \"1\"\n    show a:\n        at far over 1\n    \"2\"\n";
        let (mut vm, mut h) = vm(src);
        let mut pose = || {
            next_line(&mut vm, &mut h);
            let a = &vm.stage().shown[0];
            let values: Vec<String> = a.pose.iter().map(|(name, v)| format!("{name} {v}")).collect();
            (a.at.clone().unwrap_or_default(), values.join(" "))
        };
        // The place is not one of the template's, and the line's own values count more.
        assert_eq!(pose(), ("left".into(), "opacity 0 pos_x 0.7 y 5".into()));
        assert_eq!(pose(), ("left".into(), "opacity 1 pos_x 0.7 scale_x 0.5 scale_y 0.5 y 5".into()));
    }

    #[test]
    fn the_scenes_tag_is_the_background() {
        let src = "transform drift:\n    x 5 over 1\n\nlabel start:\n    scene bg park at left with fade:\n        at right over 9\n    show mila\n    show bg night\n    animate bg drift\n    \"1\"\n    hide bg\n    show bg day\n    \"2\"\n    scene black\n    \"3\"\n    scene\n    \"4\"\n";
        let (mut vm, mut h) = vm(src);
        let Event::Scene { image, at, with, moves } = vm.next(&mut h).unwrap() else { panic!() };
        assert_eq!((image.join(" "), at, with), ("bg park".into(), Some("left".into()), Some("fade".into())));
        assert_eq!(moves.unwrap().steps[0][0].time, 9.0);
        assert!(matches!(vm.next(&mut h).unwrap(), Event::Show { background: false, .. }));
        assert!(matches!(vm.next(&mut h).unwrap(), Event::Show { background: true, .. }));
        assert!(matches!(vm.next(&mut h).unwrap(), Event::Animate { background: true, .. }));
        assert_eq!(next_line(&mut vm, &mut h), "1");
        let stage = vm.stage().clone();
        let scene = stage.scene.as_ref().unwrap();
        assert_eq!((scene.image.join(" "), scene.at.as_deref()), ("bg night".into(), Some("right")));
        assert_eq!(scene.anim.as_deref(), Some("drift"));
        assert_eq!(stage.shown.len(), 1, "mila stays");
        assert_eq!(Stage::from_value(&stage.to_value()), stage);

        // Without a background, the tag is like any other.
        assert!(matches!(vm.next(&mut h).unwrap(), Event::Hide { background: true, .. }));
        assert!(matches!(vm.next(&mut h).unwrap(), Event::Show { background: false, .. }));
        assert_eq!(next_line(&mut vm, &mut h), "2");
        assert_eq!((vm.stage().scene.clone(), vm.stage().shown.len()), (None, 2));
        assert_eq!(next_line(&mut vm, &mut h), "3");
        assert_eq!(
            (vm.stage().scene.as_ref().unwrap().image.join(" "), vm.stage().shown.len()),
            ("black".into(), 0)
        );
        assert_eq!(next_line(&mut vm, &mut h), "4");
        assert_eq!(vm.stage().scene, None);

        // Saves from before only have the background's words.
        let old = Value::map().with("scene", Value::List(vec!["bg".into(), "park".into()]));
        let scene = Shown { image: vec!["bg".into(), "park".into()], ..Default::default() };
        assert_eq!(Stage::from_value(&old).scene, Some(scene));
        assert_eq!(Stage::from_value(&Value::map()).scene, None);
    }

    #[test]
    fn say_lines_give_their_speaker_looks() {
        let src = "define mila = Character(\"Mila\")\n\nlabel start:\n    mila happy \"1\"\n    show mila calm\n    mila sad -calm \"2\"\n    mila -sad \"3\"\n    hide mila\n    mila tears -happy \"4\"\n";
        let (mut vm, mut h) = vm(src);
        let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // Off stage: remembered for a side image, nothing shown.
        assert_eq!(next_line(&mut vm, &mut h), "1");
        assert!(vm.stage().shown.is_empty());
        assert_eq!(vm.stage().looks["mila"], words(&["happy"]));
        // On stage: shown like `show`, in place; `-calm` takes the earlier look off.
        let mut shows = Vec::new();
        loop {
            match vm.next(&mut h).unwrap() {
                Event::Show { image, earlier, .. } => shows.push((image, earlier)),
                Event::Say(l) => {
                    assert_eq!(l.text, "2");
                    break;
                }
                _ => {}
            }
        }
        assert_eq!(shows.last().unwrap(), &(words(&["mila", "sad"]), Vec::new()));
        assert_eq!(next_line(&mut vm, &mut h), "3");
        assert_eq!(vm.stage().shown[0].image, words(&["mila"]));
        assert_eq!(next_line(&mut vm, &mut h), "4");
        assert_eq!(vm.stage().looks["mila"], words(&["tears"]));
        // Saves keep them; saves from before have none.
        let stage = Stage::from_value(&vm.stage().to_value());
        assert_eq!(stage.looks["mila"], words(&["tears"]));
        assert!(Stage::from_value(&Value::map()).looks.is_empty());
    }

    #[test]
    fn one_line_looks_are_put_back() {
        let src = "define mila = Character(\"Mila\", { image = \"m\" })

label start:
    show m calm
    mila @ laugh \"1\"
    \"2\"
    hide m
    mila sad @ cry \"3\"
    \"4\"
";
        let (mut vm, mut h) = vm(src);
        let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(next_line(&mut vm, &mut h), "1");
        assert_eq!(vm.stage().shown[0].image, words(&["m", "laugh"]));
        // A save on the line keeps what to put back.
        let stage = Stage::from_value(&vm.stage().to_value());
        assert_eq!(stage.kept["m"].shown, Some((words(&["m", "calm"]), Vec::new())));
        assert_eq!(next_line(&mut vm, &mut h), "2");
        assert_eq!(vm.stage().shown[0].image, words(&["m", "calm"]));
        assert!(vm.stage().kept.is_empty());
        assert_eq!(next_line(&mut vm, &mut h), "3");
        assert_eq!(vm.stage().looks["m"], words(&["sad", "cry"]));
        assert_eq!(next_line(&mut vm, &mut h), "4");
        assert_eq!(vm.stage().looks["m"], words(&["sad"]));
    }

    #[test]
    fn a_captions_one_line_looks_last_until_the_choice() {
        let src = "define mila = Character(\"Mila\", { image = \"m\" })

label start:
    show m calm
    menu:
        mila @ laugh \"Which?\"
        \"A\":
            \"a\"
        \"B\":
            \"b\"
";
        let (mut vm, mut h) = vm(src);
        assert_eq!(next_line(&mut vm, &mut h), "menu:A|B");
        assert_eq!(vm.stage().shown[0].image, ["m", "laugh"]);
        vm.choose(&mut h, 1).unwrap();
        assert_eq!(next_line(&mut vm, &mut h), "b");
        assert_eq!(vm.stage().shown[0].image, ["m", "calm"]);
        assert!(vm.stage().kept.is_empty());
    }

    #[test]
    fn one_line_looks_survive_loads_and_rollback() {
        let src = "define mila = Character(\"Mila\", { image = \"m\" })

label start:
    show m calm
    mila @ laugh \"1\"
    \"2\"
    mila sad @ cry \"3\"
    \"4\"
";
        let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let (mut vm1, mut h1) = vm(src);
        assert_eq!(next_line(&mut vm1, &mut h1), "1");
        let save = vm1.save().unwrap();
        // Loaded on the line: the look shows, and the next line puts it back once.
        let (mut vm2, mut h2) = vm(src);
        vm2.load(&mut h2, &save).unwrap();
        assert_eq!(vm2.stage().shown[0].image, words(&["m", "laugh"]));
        assert_eq!(next_line(&mut vm2, &mut h2), "1");
        assert_eq!(next_line(&mut vm2, &mut h2), "2");
        assert_eq!(vm2.stage().shown[0].image, words(&["m", "calm"]));
        assert!(vm2.stage().kept.is_empty());
        // Back onto the line and forward again.
        assert!(vm2.rollback(&mut h2).unwrap());
        assert_eq!(vm2.stage().shown[0].image, words(&["m", "laugh"]));
        assert!(vm2.roll_forward(&mut h2).unwrap());
        assert_eq!(vm2.stage().shown[0].image, words(&["m", "calm"]));
        assert!(vm2.stage().kept.is_empty());
        // The same off stage.
        let (mut vm3, mut h3) = vm(&src.replace(
            "    show m calm
",
            "",
        ));
        assert_eq!(next_line(&mut vm3, &mut h3), "1");
        assert_eq!(next_line(&mut vm3, &mut h3), "2");
        assert_eq!(next_line(&mut vm3, &mut h3), "3");
        let save = vm3.save().unwrap();
        let (mut vm4, mut h4) = vm(&src.replace(
            "    show m calm
",
            "",
        ));
        vm4.load(&mut h4, &save).unwrap();
        assert_eq!(next_line(&mut vm4, &mut h4), "3");
        assert_eq!(next_line(&mut vm4, &mut h4), "4");
        assert_eq!(vm4.stage().looks["m"], words(&["sad"]));
        assert!(vm4.stage().kept.is_empty());
    }

    #[test]
    fn shows_keep_the_words_shown_before() {
        let src = "label start:\n    show a serious\n    show a shut\n    \"1\"\n    show a serious at left\n    \"2\"\n    show a\n    \"3\"\n    show a hat serious\n    show a serious\n    \"4\"\n    hide a\n    show a shut\n    \"5\"\n    show a serious\n    scene bg\n    show a\n    \"6\"\n";
        let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let a = |vm: &Vm| (vm.stage().shown[0].earlier.clone(), vm.stage().shown[0].image[1..].to_vec());
        let (mut vm, mut h) = vm(src);

        // The event carries what the stage keeps: two shows before a line are both there.
        let mut events = Vec::new();
        loop {
            match vm.next(&mut h).unwrap() {
                Event::Show { image, earlier, .. } => events.push((earlier, image)),
                Event::Say(_) => break,
                e => panic!("{e:?}"),
            }
        }
        assert_eq!(
            events,
            [(words(&[]), words(&["a", "serious"])), (words(&["serious"]), words(&["a", "shut"]))]
        );
        assert_eq!(next_line(&mut vm, &mut h), "2");
        // A word asked for again counts from now: it follows what came after it before.
        assert_eq!(a(&vm), (words(&["shut"]), words(&["serious"])));
        let save = vm.save().unwrap();
        assert_eq!(next_line(&mut vm, &mut h), "3");
        assert_eq!(a(&vm), (words(&["shut", "serious"]), words(&[])));
        assert_eq!(next_line(&mut vm, &mut h), "4");
        assert_eq!(a(&vm), (words(&["shut", "hat"]), words(&["serious"])));

        assert!(vm.rollback(&mut h).unwrap());
        assert_eq!(a(&vm), (words(&["shut", "serious"]), words(&[])));
        assert!(vm.roll_forward(&mut h).unwrap());
        assert_eq!(a(&vm), (words(&["shut", "hat"]), words(&["serious"])));
        assert_eq!(next_line(&mut vm, &mut h), "4");

        // `hide` and `scene` forget them.
        assert_eq!(next_line(&mut vm, &mut h), "5");
        assert_eq!(a(&vm), (words(&[]), words(&["shut"])));
        assert_eq!(next_line(&mut vm, &mut h), "6");
        assert_eq!(a(&vm), (words(&[]), words(&[])));

        let (mut loaded, mut h2) = super::tests::vm(src);
        loaded.load(&mut h2, &save).unwrap();
        assert_eq!(a(&loaded), (words(&["shut"]), words(&["serious"])));
        // Saves from before have no earlier words.
        let old = Value::map()
            .with("shown", Value::List(vec![Value::map().with("image", Value::List(vec!["a".into()]))]));
        assert!(Stage::from_value(&old).shown[0].earlier.is_empty());
    }

    #[test]
    fn shows_take_looks_off() {
        let src = "label start:\n    show a happy hat\n    show a -hat\n    show a sad\n    show a -happy at left\n    show a hat -sad\n    show b -hat smile\n    show b -b\n    \"1\"\n    \"2\"\n";
        let (mut vm, mut h) = vm(src);
        let words = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        for (image, earlier) in [
            ("a happy hat", ""),
            // The others stay as they are.
            ("a happy", ""),
            ("a sad", "happy"),
            // Looks from before come off too, and the image keeps its place unless told.
            ("a sad", ""),
            ("a hat", ""),
            // Nothing to take off: it just shows. The tag itself is not a look.
            ("b smile", ""),
            ("b smile", ""),
        ] {
            let Event::Show { image: i, earlier: e, .. } = vm.next(&mut h).unwrap() else { panic!() };
            assert_eq!((i, e), (words(image), words(earlier)));
        }
        assert_eq!(next_line(&mut vm, &mut h), "1");
        assert_eq!(vm.stage().shown[0].at.as_deref(), Some("left"));
        let before = vm.stage().clone();
        assert_eq!(next_line(&mut vm, &mut h), "2");
        assert!(vm.rollback(&mut h).unwrap());
        assert_eq!(vm.stage(), &before);
        // Images to load ahead have no `-word` in their names.
        let images = vm.upcoming(Some("start"), 100);
        assert_eq!(images, ["a happy hat", "a", "a sad", "a hat", "b smile", "b"].map(words));
        let err = compile(&[("t.kulisa", "label start:\n    show a -\n")]).unwrap_err().to_string();
        assert!(err.contains("expected a look after `-`, like `show mila -tears`"), "{err}");
    }

    #[test]
    fn upcoming_images_follow_branches_jumps_and_calls() {
        let src = r#"label start:
    scene park
    "One."
    show mila smile
    call aside
    menu:
        "Left":
            scene left road
        "Right":
            jump right
    "End."

label aside:
    show cat
    return

label right:
    scene right road
"#;
        let (mut vm, mut h) = vm(src);
        let words = |v: Vec<Vec<String>>| v.into_iter().map(|w| w.join(" ")).collect::<Vec<_>>();
        assert_eq!(
            words(vm.upcoming(Some("start"), 100)),
            ["park", "mila smile", "cat", "left road", "right road"]
        );
        assert_eq!(next_line(&mut vm, &mut h), "One.");
        // From the line on: the park is behind.
        assert_eq!(words(vm.upcoming(None, 100)), ["mila smile", "cat", "left road", "right road"]);
        // A small budget stops early.
        assert_eq!(words(vm.upcoming(None, 2)), ["mila smile"]);
    }
}
