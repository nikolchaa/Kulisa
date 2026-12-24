//! Compiler: syntax trees of all story files into one [`Program`] of per-label bytecode.
//!
//! Luau parts become [`Chunk`]s that the host compiles; the VM refers to them by id.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use kulisa_core::markup;

use crate::ast::*;
use crate::diag::{Diagnostic, Diagnostics, Loc, suggest};
use crate::moves::Moves;
use crate::tags::{Tagged, split};
use crate::{Language, lang_key};

pub type ChunkId = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChunkKind {
    /// Evaluates to a value: conditions, `[interpolation]`, `define`/`default` values,
    /// character names.
    Expr,
    /// Runs for its effects: `$` lines and `lua:` blocks.
    Stmt,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    pub id: ChunkId,
    pub kind: ChunkKind,
    pub source: String,
    pub loc: Loc,
}

impl Chunk {
    /// The Luau to compile. A block of several lines starts at its line in the story, so the
    /// lines Luau counts are the story's.
    pub fn luau(&self) -> String {
        match self.kind {
            ChunkKind::Expr => format!("return ({})", self.source),
            ChunkKind::Stmt if self.source.contains('\n') => "\n".repeat(self.loc.line - 1) + &self.source,
            ChunkKind::Stmt => self.source.clone(),
        }
    }

    /// The chunk name for Luau, which starts errors with `name:line:`. Code on one line is
    /// always Luau's line 1, so its name has the story's: `story/a.kulisa:20:1:`.
    pub fn name(&self) -> String {
        let block = self.source.contains('\n');
        if block { format!("@{}", self.loc.file) } else { format!("@{}:{}", self.loc.file, self.loc.line) }
    }

    /// Where a Luau error in this code is, and its text. An error in a helper defined
    /// elsewhere is reported here, with its own place left in the text.
    pub fn locate(&self, error: &str) -> (Loc, String) {
        let first = error.lines().next().unwrap_or(error).trim();
        let own = || {
            let rest = first.strip_prefix(self.loc.file.as_str())?.strip_prefix(':')?;
            let (line, text) = rest.split_once(':')?;
            let line: usize = line.parse().ok()?;
            let last = self.loc.line + self.source.matches('\n').count();
            let text = text.strip_prefix("1:").unwrap_or(text).trim();
            (self.loc.line..=last).contains(&line).then(|| (line, text.to_string()))
        };
        match own() {
            Some((line, text)) => (Loc { line, ..self.loc.clone() }, text),
            None => (self.loc.clone(), first.to_string()),
        }
    }

    /// A Luau syntax error in this code. [`Diagnostics::with_lines`] adds the story's line.
    pub fn syntax_error(&self, error: &str) -> Diagnostic {
        let (loc, text) = self.locate(error);
        Diagnostic::new(loc, format!("Luau: {text}"), &self.source)
    }
}

/// Dialogue text: literal parts and `[expression]` parts.
#[derive(Clone, Debug, PartialEq)]
pub enum TextPart {
    Lit(String),
    Expr(ChunkId),
}

#[derive(Clone, Debug, PartialEq)]
pub struct SayOp {
    /// Chunk evaluating the character (`define`d value), and its name in the script.
    pub who: Option<(ChunkId, String)>,
    pub text: Vec<TextPart>,
    /// The text as written, which finds its translation.
    pub source: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChoiceOp {
    pub text: Vec<TextPart>,
    /// The text as written, which finds its translation.
    pub source: String,
    pub guard: Option<ChunkId>,
    /// Op index the choice continues at.
    pub target: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Say(SayOp),
    /// The looks a say line gives its speaker (`mila happy "..."`): `who` evaluates the
    /// character, whose `image` option (or its name) is the image tag.
    /// `temp` looks (after `@`) last for the line: the speaker's look before them is kept
    /// until the [`Op::Unlook`] after the line.
    Look {
        who: ChunkId,
        name: String,
        looks: Vec<String>,
        temp: Vec<String>,
    },
    /// Puts back the look kept by a `Look` with `temp` looks.
    Unlook {
        who: ChunkId,
        name: String,
    },
    Menu {
        caption: Option<SayOp>,
        choices: Vec<ChoiceOp>,
    },
    Exec(ChunkId),
    /// Continues at `target` when `cond` is falsy (nil or false).
    JumpIfNot {
        cond: ChunkId,
        target: u32,
    },
    Goto(u32),
    Jump(String),
    Call(String),
    Return,
    Scene {
        image: Vec<String>,
        at: Option<String>,
        with: Option<String>,
        moves: Option<Arc<Moves>>,
    },
    Show {
        image: Vec<String>,
        at: Option<String>,
        with: Option<String>,
        moves: Option<Arc<Moves>>,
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
    Movie(String),
    /// Asks the player to type; the answer goes to story variable `var` (`current` reads its
    /// value, to start the field with).
    Input {
        var: Option<String>,
        current: Option<ChunkId>,
        prompt: SayOp,
    },
    Animate {
        tag: String,
        transform: Option<String>,
    },
}

impl Op {
    /// Ops that wait for the player (and where checkpoints and saves happen).
    pub fn blocks(&self) -> bool {
        matches!(self, Op::Say(_) | Op::Menu { .. } | Op::Pause(_) | Op::Movie(_) | Op::Input { .. })
    }
}

/// One source statement inside a label.
#[derive(Clone, Debug, PartialEq)]
pub struct StmtInfo {
    pub first_op: u32,
    /// FNV-1a of the statement's first line; identifies it across script edits.
    pub hash: u64,
    /// Identifies the line or menu for seen lines and chosen choices: the hash, plus the
    /// caption and choice texts for a menu (whose first line is just `menu:`).
    pub key: u64,
    pub loc: Loc,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LabelCode {
    pub name: String,
    pub loc: Loc,
    pub ops: Vec<Op>,
    pub stmts: Vec<StmtInfo>,
    /// Statement index of each op.
    pub op_stmt: Vec<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    pub labels: HashMap<String, LabelCode>,
    pub chunks: Vec<Chunk>,
    /// `define` constants, in source order.
    pub defines: Vec<(String, ChunkId)>,
    /// `default` story variables, in source order.
    pub defaults: Vec<(String, ChunkId)>,
    /// Top-level `lua:` blocks, in source order.
    pub init: Vec<ChunkId>,
    /// `transform`s by name.
    pub transforms: HashMap<String, Transform>,
    /// Translated text by language code, then by [`crate::lang_key`].
    pub translations: HashMap<String, HashMap<String, Vec<TextPart>>>,
    /// The texts with `{tags}`, for [`Program::tag_errors`].
    pub(crate) tagged: Vec<Tagged>,
}

impl Program {
    pub fn chunk(&self, id: ChunkId) -> &Chunk {
        &self.chunks[id as usize]
    }

    /// The first line that plays steps on what it shows.
    pub fn first_steps(&self) -> Option<&Loc> {
        let plays =
            |op: &Op| matches!(op, Op::Show { moves: Some(_), .. } | Op::Scene { moves: Some(_), .. });
        let lines = self.labels.values().flat_map(|l| {
            let ops = l.ops.iter().zip(&l.op_stmt).filter(move |(op, _)| plays(op));
            ops.map(|(_, stmt)| &l.stmts[*stmt as usize].loc)
        });
        lines.min_by_key(|loc| (&loc.file, loc.line))
    }
}

pub(crate) fn fnv1a(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

struct Compiler<'a> {
    program: Program,
    errors: Vec<Diagnostic>,
    labels: HashSet<String>,
    characters: HashSet<String>,
    /// Translation keys of the text the story shows.
    shown: HashSet<String>,
    lines: &'a HashMap<String, Vec<String>>,
}

/// Compiles story files (`(name, source)` pairs) into one program.
pub fn compile(files: &[(&str, &str)]) -> Result<Program, Diagnostics> {
    compile_translated(files, &[])
}

/// Compiles story files with their translations; `[expressions]` in translated text are checked
/// like the story's own, and errors point into the language file.
pub fn compile_translated(files: &[(&str, &str)], languages: &[Language]) -> Result<Program, Diagnostics> {
    let mut errors = Vec::new();
    let mut parsed = Vec::new();
    for (name, src) in files {
        match crate::parse(name, src) {
            Ok(f) => parsed.push(f),
            Err(e) => errors.extend(e),
        }
    }
    let lines: HashMap<String, Vec<String>> = files
        .iter()
        .copied()
        .chain(languages.iter().map(|l| (l.file.as_str(), l.source.as_str())))
        .map(|(n, s)| (n.to_string(), s.lines().map(str::to_string).collect()))
        .collect();
    let mut c = Compiler {
        program: Program::default(),
        errors,
        labels: HashSet::new(),
        characters: HashSet::new(),
        shown: HashSet::new(),
        lines: &lines,
    };
    c.declare(&parsed);
    for f in &parsed {
        for l in &f.labels {
            if !c.program.labels.contains_key(&l.name) {
                let code = c.label(l);
                c.program.labels.insert(l.name.clone(), code);
            }
        }
    }
    for language in languages {
        let mut table = HashMap::new();
        for (key, e) in &language.entries {
            if c.shown.contains(key) {
                table.insert(key.clone(), c.text(&e.text, &e.loc, false));
            } else if markup::parse(&e.source).is_ok() {
                // Interface text has no `[expressions]`, and brackets in it are just brackets.
                // With `{name}` for `kulisa.t` to fill in, it is no markup yet.
                c.tagged(&e.text.replace('[', "[["), &e.loc, false);
            }
        }
        c.program.translations.insert(language.code.clone(), table);
    }
    if c.errors.is_empty() {
        return Ok(c.program);
    }
    for mut e in c.program.tag_errors(None) {
        e.line_text = c.line(&e.loc).to_string();
        c.errors.push(e);
    }
    Err(Diagnostics(c.errors))
}

impl Compiler<'_> {
    fn line(&self, loc: &Loc) -> &str {
        self.lines.get(&loc.file).and_then(|l| l.get(loc.line - 1)).map_or("", String::as_str)
    }

    fn error(&mut self, loc: &Loc, msg: impl Into<String>) {
        let d = Diagnostic::new(loc.clone(), msg, self.line(loc));
        self.errors.push(d);
    }

    fn chunk(&mut self, kind: ChunkKind, source: &str, loc: &Loc) -> ChunkId {
        let id = self.program.chunks.len() as ChunkId;
        self.program.chunks.push(Chunk { id, kind, source: source.to_string(), loc: loc.clone() });
        id
    }

    /// Collects labels, defines and defaults across files and reports duplicates.
    fn declare(&mut self, files: &[File]) {
        let mut label_locs: HashMap<String, Loc> = HashMap::new();
        let mut names: HashMap<String, Loc> = HashMap::new();
        for f in files {
            for l in &f.labels {
                if let Some(first) = label_locs.get(&l.name) {
                    let msg =
                        format!("label `{}` is already defined at {}:{}", l.name, first.file, first.line);
                    self.error(&l.loc, msg);
                } else {
                    label_locs.insert(l.name.clone(), l.loc.clone());
                }
            }
            for (bindings, is_define) in [(&f.defines, true), (&f.defaults, false)] {
                for b in bindings {
                    if let Some(first) = names.get(&b.name) {
                        let msg = format!("`{}` is already defined at {}:{}", b.name, first.file, first.line);
                        self.error(&b.loc, msg);
                        continue;
                    }
                    names.insert(b.name.clone(), b.loc.clone());
                    let id = self.chunk(ChunkKind::Expr, &b.expr, &b.expr_loc);
                    if is_define {
                        self.characters.insert(b.name.clone());
                        self.program.defines.push((b.name.clone(), id));
                    } else {
                        self.program.defaults.push((b.name.clone(), id));
                    }
                }
            }
            for t in &f.transforms {
                if let Some(first) = self.program.transforms.get(&t.name) {
                    let msg = format!(
                        "transform `{}` is already defined at {}:{}",
                        t.name, first.loc.file, first.loc.line
                    );
                    self.error(&t.loc, msg);
                } else {
                    self.program.transforms.insert(t.name.clone(), t.clone());
                }
            }
            for code in &f.init {
                let id = self.chunk(ChunkKind::Stmt, &code.code, &code.loc);
                self.program.init.push(id);
            }
        }
        self.labels = label_locs.into_keys().collect();
        self.order_defines();
        self.own_places(files);
    }

    /// Steps can go to a `transform` that only sets values, like to a place.
    fn own_places(&mut self, files: &[File]) {
        for (name, loc) in files.iter().flat_map(|f| &f.places) {
            if self.program.transforms.get(name).is_some_and(|t| !t.moves.still()) {
                self.error(loc, format!("`{name}` moves, and a step can only go to a place, or to a `transform` that sets values at once"));
            }
        }
        // One may go to another.
        let mut names: Vec<String> = self.program.transforms.keys().cloned().collect();
        names.sort();
        for name in &names {
            for round in 0.. {
                let transforms = &self.program.transforms;
                let Some(moves) = transforms[name].moves.with_places(transforms) else { break };
                if round == names.len() {
                    let loc = transforms[name].loc.clone();
                    self.error(&loc, format!("`{name}` goes to itself"));
                    break;
                }
                self.program.transforms.get_mut(name).unwrap().moves = Arc::new(moves);
            }
        }
    }

    /// Puts each `define` after the defines it uses, so they may refer to each other whatever
    /// file they are in (`define narrator2 = Character(mila.name)` before `define mila`). The
    /// order is otherwise kept; names in a cycle keep theirs too.
    fn order_defines(&mut self) {
        let names: HashSet<&str> = self.program.defines.iter().map(|(n, _)| n.as_str()).collect();
        let deps: Vec<HashSet<String>> = self
            .program
            .defines
            .iter()
            .map(|(name, id)| {
                names_used(&self.program.chunks[*id as usize].source)
                    .into_iter()
                    .filter(|n| n != name && names.contains(n.as_str()))
                    .collect()
            })
            .collect();
        let mut left: Vec<usize> = (0..deps.len()).collect();
        let mut done: HashSet<&str> = HashSet::new();
        let mut order = Vec::with_capacity(left.len());
        while !left.is_empty() {
            let ready =
                left.iter().position(|&i| deps[i].iter().all(|d| done.contains(d.as_str()))).unwrap_or(0);
            let i = left.remove(ready);
            done.insert(self.program.defines[i].0.as_str());
            order.push(i);
        }
        let old = self.program.defines.clone();
        self.program.defines = order.into_iter().map(|i| old[i].clone()).collect();
    }

    fn label(&mut self, l: &Label) -> LabelCode {
        let mut code = LabelCode {
            name: l.name.clone(),
            loc: l.loc.clone(),
            ops: vec![],
            stmts: vec![],
            op_stmt: vec![],
        };
        self.block(&l.body, &mut code);
        // Falling off the end of a label returns (or ends the story when nothing called it).
        let end_stmt = code.stmts.len().saturating_sub(1) as u32;
        code.ops.push(Op::Return);
        code.op_stmt.push(end_stmt);
        code
    }

    fn emit(code: &mut LabelCode, op: Op) -> u32 {
        code.ops.push(op);
        code.op_stmt.push(code.stmts.len().saturating_sub(1) as u32);
        code.ops.len() as u32 - 1
    }

    fn patch(code: &mut LabelCode, at: u32, to: u32) {
        match &mut code.ops[at as usize] {
            Op::Goto(t) | Op::JumpIfNot { target: t, .. } => *t = to,
            _ => unreachable!("only jumps are patched"),
        }
    }

    fn block(&mut self, body: &[Stmt], code: &mut LabelCode) {
        for s in body {
            code.stmts.push(StmtInfo {
                first_op: code.ops.len() as u32,
                hash: fnv1a(&s.source),
                key: match &s.kind {
                    StmtKind::Menu { caption, choices } => {
                        let mut text = s.source.clone();
                        for t in caption.iter().map(|c| &c.text).chain(choices.iter().map(|c| &c.text)) {
                            text.push('\n');
                            text.push_str(t);
                        }
                        fnv1a(&text)
                    }
                    _ => fnv1a(&s.source),
                },
                loc: s.loc.clone(),
            });
            self.stmt(s, code);
        }
    }

    fn target(&mut self, name: &str, loc: &Loc) {
        if !self.labels.contains(name) {
            let hint = suggest(name, self.labels.iter().map(String::as_str))
                .map(|s| format!("; did you mean `{s}`?"))
                .unwrap_or_default();
            self.error(loc, format!("unknown label `{name}`{hint}"));
        }
    }

    /// `quoted`: the text is a string in the story that starts at `loc`.
    fn text(&mut self, text: &str, loc: &Loc, quoted: bool) -> Vec<TextPart> {
        self.tagged(text, loc, quoted);
        let mut parts = Vec::new();
        for (_, part, value) in split(text).unwrap_or_else(|e| {
            self.error(loc, e);
            Vec::new()
        }) {
            if value {
                if part.is_empty() {
                    self.error(loc, "empty `[]` in text; put an expression inside, like `[trust]`");
                }
                parts.push(TextPart::Expr(self.chunk(ChunkKind::Expr, part, loc)));
            } else if let Some(TextPart::Lit(lit)) = parts.last_mut() {
                lit.push_str(part);
            } else if !part.is_empty() {
                parts.push(TextPart::Lit(part.to_string()));
            }
        }
        if parts.is_empty() {
            parts.push(TextPart::Lit(String::new()));
        }
        parts
    }

    fn tagged(&mut self, text: &str, loc: &Loc, quoted: bool) {
        if text.contains(['{', '}']) {
            self.program.tagged.push(Tagged { text: text.to_string(), loc: loc.clone(), quoted });
        }
    }

    fn say(&mut self, s: &Say) -> SayOp {
        let who = s.who.as_ref().map(|(name, loc)| {
            if !self.characters.contains(name) {
                let hint = suggest(name, self.characters.iter().map(String::as_str))
                    .map(|c| format!("; did you mean `{c}`?"))
                    .unwrap_or_else(|| {
                        format!("; define it first, like `define {name} = Character(\"Name\")`")
                    });
                self.error(loc, format!("unknown character `{name}`{hint}"));
            }
            (self.chunk(ChunkKind::Expr, name, loc), name.clone())
        });
        let speaker = s.who.as_ref().map(|(name, _)| name.as_str());
        self.shown.insert(lang_key(speaker, &s.text));
        self.shown.insert(lang_key(None, &s.text));
        SayOp { who, text: self.text(&s.text, &s.text_loc, true), source: s.text.clone() }
    }

    /// A say line's looks, as their own op before the line.
    /// Returns the op that undoes one-line (`@`) looks after the line, if any.
    fn look(code: &mut LabelCode, op: &SayOp, say: &Say) -> Option<Op> {
        let (who, name) = op.who.clone()?;
        if say.looks.is_empty() {
            return None;
        }
        let at = say.looks.iter().position(|l| l == "@").unwrap_or(say.looks.len());
        let (looks, temp) = (say.looks[..at].to_vec(), say.looks[(at + 1).min(say.looks.len())..].to_vec());
        let undo = (!temp.is_empty()).then(|| Op::Unlook { who, name: name.clone() });
        Self::emit(code, Op::Look { who, name, looks, temp });
        undo
    }

    /// What `at NAME` and the lines below it do. A `transform` with that name plays before the
    /// lines; any other name is a place.
    fn at(
        &mut self,
        at: &Option<(String, Loc)>,
        moves: &Option<Arc<Moves>>,
    ) -> (Option<String>, Option<Arc<Moves>>) {
        let transforms = &self.program.transforms;
        let moves = moves.as_ref().map(|m| m.with_places(transforms).map_or_else(|| m.clone(), Arc::new));
        let Some((name, loc)) = at else { return (None, moves) };
        let Some(transform) = transforms.get(name).map(|t| t.moves.clone()) else {
            return (Some(name.clone()), moves);
        };
        let Some(moves) = moves else { return (None, Some(transform)) };
        if transform.times != 1 {
            self.error(loc, format!("`{name}` ends with `repeat`, so there can be no lines below it here"));
        }
        let steps = transform.steps.iter().chain(&moves.steps).cloned().collect();
        (None, Some(Arc::new(Moves { steps, times: moves.times })))
    }

    fn stmt(&mut self, s: &Stmt, code: &mut LabelCode) {
        match &s.kind {
            StmtKind::Say(say) => {
                let op = self.say(say);
                let undo = Self::look(code, &op, say);
                Self::emit(code, Op::Say(op));
                if let Some(undo) = undo {
                    Self::emit(code, undo);
                }
            }
            StmtKind::Menu { caption, choices } => {
                // A caption's one-line looks last until a choice is made.
                let mut undo = None;
                let caption = caption.as_ref().map(|c| {
                    let op = self.say(c);
                    undo = Self::look(code, &op, c);
                    op
                });
                self.shown.extend(choices.iter().map(|c| lang_key(None, &c.text)));
                let ops: Vec<ChoiceOp> = choices
                    .iter()
                    .map(|c| ChoiceOp {
                        text: self.text(&c.text, &c.text_loc, true),
                        source: c.text.clone(),
                        guard: c.guard.as_ref().map(|(g, loc)| self.chunk(ChunkKind::Expr, g, loc)),
                        target: 0,
                    })
                    .collect();
                let menu = Self::emit(code, Op::Menu { caption, choices: ops });
                let mut ends = Vec::new();
                for (i, choice) in choices.iter().enumerate() {
                    let start = code.ops.len() as u32;
                    if let Op::Menu { choices, .. } = &mut code.ops[menu as usize] {
                        choices[i].target = start;
                    }
                    if let Some(undo) = &undo {
                        Self::emit(code, undo.clone());
                    }
                    self.block(&choice.body, code);
                    ends.push(Self::emit(code, Op::Goto(0)));
                }
                let end = code.ops.len() as u32;
                ends.into_iter().for_each(|g| Self::patch(code, g, end));
            }
            StmtKind::If { branches } => {
                let mut ends = Vec::new();
                for b in branches {
                    let skip = b.cond.as_ref().map(|(cond, loc)| {
                        let id = self.chunk(ChunkKind::Expr, cond, loc);
                        Self::emit(code, Op::JumpIfNot { cond: id, target: 0 })
                    });
                    self.block(&b.body, code);
                    if let Some(skip) = skip {
                        ends.push(Self::emit(code, Op::Goto(0)));
                        let next = code.ops.len() as u32;
                        Self::patch(code, skip, next);
                    }
                }
                let end = code.ops.len() as u32;
                ends.into_iter().for_each(|g| Self::patch(code, g, end));
            }
            StmtKind::Jump { target, target_loc } => {
                self.target(target, target_loc);
                Self::emit(code, Op::Jump(target.clone()));
            }
            StmtKind::Call { target, target_loc } => {
                self.target(target, target_loc);
                Self::emit(code, Op::Call(target.clone()));
            }
            StmtKind::Return => {
                Self::emit(code, Op::Return);
            }
            StmtKind::Pass => {}
            StmtKind::Lua(c) => {
                let id = self.chunk(ChunkKind::Stmt, &c.code, &c.loc);
                Self::emit(code, Op::Exec(id));
            }
            StmtKind::Scene { image, at, with, moves } => {
                let (at, moves) = self.at(at, moves);
                Self::emit(code, Op::Scene { image: image.clone(), at, with: with.clone(), moves });
            }
            StmtKind::Show { image, at, with, moves } => {
                let (at, moves) = self.at(at, moves);
                Self::emit(code, Op::Show { image: image.clone(), at, with: with.clone(), moves });
            }
            StmtKind::Hide { tag, with } => {
                Self::emit(code, Op::Hide { tag: tag.clone(), with: with.clone() });
            }
            StmtKind::Animate { tag, transform } => {
                if let Some((name, loc)) = transform {
                    let transforms = &self.program.transforms;
                    if !transforms.contains_key(name) {
                        let hint = suggest(name, transforms.keys().map(String::as_str))
                            .map(|s| format!("; did you mean `{s}`?"))
                            .unwrap_or_else(|| format!("; define it first, like `transform {name}:`"));
                        self.error(loc, format!("unknown transform `{name}`{hint}"));
                    } else if transforms[name].moves.go_places() {
                        let instead = format!("use `show {tag} at {name}`");
                        self.error(loc, format!("`animate` moves {tag} from where it stands, and `{name}` goes to a place; {instead}"));
                    }
                }
                let transform = transform.as_ref().map(|(name, _)| name.clone());
                Self::emit(code, Op::Animate { tag: tag.clone(), transform });
            }
            StmtKind::With(t) => {
                Self::emit(code, Op::With(t.clone()));
            }
            StmtKind::Play { channel, file, fade, looping } => {
                let op =
                    Op::Play { channel: channel.clone(), file: file.clone(), fade: *fade, looping: *looping };
                Self::emit(code, op);
            }
            StmtKind::Stop { channel, fade } => {
                Self::emit(code, Op::Stop { channel: channel.clone(), fade: *fade });
            }
            StmtKind::Pause(secs) => {
                Self::emit(code, Op::Pause(*secs));
            }
            StmtKind::Movie(file) => {
                Self::emit(code, Op::Movie(file.clone()));
            }
            StmtKind::Input { var, prompt } => {
                let prompt = self.say(prompt);
                let current = var.as_ref().map(|(v, loc)| self.chunk(ChunkKind::Expr, v, loc));
                Self::emit(code, Op::Input { var: var.as_ref().map(|(v, _)| v.clone()), current, prompt });
            }
        }
    }
}

/// The names a Luau expression mentions, leaving out strings and fields (`a.b` uses `a`).
fn names_used(src: &str) -> Vec<String> {
    let chars: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' || c == '\'' || c == '`' {
            i += 1;
            while i < chars.len() && chars[i] != c {
                i += if chars[i] == '\\' { 2 } else { 1 };
            }
            i += 1;
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            // After `.` (but not `..`, joining strings) the name is a field.
            let before: Vec<&char> =
                chars[..start].iter().rev().filter(|c| !c.is_whitespace()).take(2).collect();
            let field = before.first() == Some(&&'.') && before.get(1) != Some(&&'.');
            if !field {
                out.push(chars[start..i].iter().collect());
            }
        } else {
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compile_one(src: &str) -> Program {
        compile(&[("t.kulisa", src)]).unwrap_or_else(|e| panic!("{e}"))
    }

    fn errors(src: &str) -> String {
        compile(&[("t.kulisa", src)]).unwrap_err().to_string()
    }

    #[test]
    fn lays_out_menus_and_ifs() {
        let p = compile_one(
            "define m = Character(\"M\")\nlabel start:\n    menu:\n        \"A\":\n            m \"a\"\n        \"B\" if ok:\n            \"b\"\n    if x:\n        \"x\"\n    else:\n        \"y\"\n    \"end\"\n",
        );
        let ops = &p.labels["start"].ops;
        let Op::Menu { choices, .. } = &ops[0] else { panic!() };
        assert_eq!(choices[0].target, 1);
        assert!(matches!(ops[1], Op::Say(_)));
        assert_eq!(ops[2], Op::Goto(5));
        assert_eq!(choices[1].target, 3);
        assert!(choices[1].guard.is_some());
        assert_eq!(ops[4], Op::Goto(5));
        assert!(matches!(ops[5], Op::JumpIfNot { target: 8, .. }));
        assert_eq!(ops[7], Op::Goto(9));
        assert!(matches!(&ops[9], Op::Say(s) if s.text == vec![TextPart::Lit("end".into())]));
        assert_eq!(ops[10], Op::Return, "implicit return at the end of a label");
        // Statements: menu, m "a", "b", if, "x", "y", "end".
        let firsts: Vec<u32> = p.labels["start"].stmts.iter().map(|s| s.first_op).collect();
        assert_eq!(firsts, vec![0, 1, 3, 5, 6, 8, 9]);
    }

    #[test]
    fn interpolates_text() {
        let p = compile_one("label s:\n    \"Trust: [trust]. [[not this]] [ a.b ]![bag[2]]\"\n");
        let Op::Say(s) = &p.labels["s"].ops[0] else { panic!() };
        assert_eq!(s.text.len(), 6);
        assert_eq!(s.text[0], TextPart::Lit("Trust: ".into()));
        let TextPart::Expr(id) = s.text[1] else { panic!() };
        assert_eq!(p.chunk(id).source, "trust");
        assert_eq!(s.text[2], TextPart::Lit(". [not this]] ".into()));
        let TextPart::Expr(id) = s.text[3] else { panic!() };
        assert_eq!(p.chunk(id).source, "a.b");
        let TextPart::Expr(id) = s.text[5] else { panic!() };
        assert_eq!(p.chunk(id).source, "bag[2]", "brackets nest");
    }

    #[test]
    fn luau_errors_name_story_lines() {
        let src = "label start:\n    $ x = 1\n    lua:\n        a = 1\n\n        b = 2\n    if x > 0:\n        pass\n";
        let p = compile_one(src);
        let [line, block, test] = &p.chunks[..] else { panic!("{:?}", p.chunks) };
        assert_eq!((line.name(), line.luau()), ("@t.kulisa:2".into(), "x = 1".into()));
        assert_eq!((block.name(), block.luau()), ("@t.kulisa".into(), "\n\n\na = 1\n\nb = 2".into()));
        assert_eq!((test.name(), test.luau()), ("@t.kulisa:7".into(), "return (x > 0)".into()));

        let at = |c: &Chunk, error: &str| {
            let (loc, text) = c.locate(error);
            (loc.line, loc.col, text)
        };
        assert_eq!(at(line, "t.kulisa:2:1: no\nstack traceback:"), (2, 7, "no".into()));
        assert_eq!(at(block, "t.kulisa:6: no"), (6, 9, "no".into()));
        // A helper's error shows at the line that called it, and keeps its own place.
        assert_eq!(at(line, "t.kulisa:6: no"), (2, 7, "t.kulisa:6: no".into()));
        assert_eq!(at(line, "a.kulisa:2:1: no"), (2, 7, "a.kulisa:2:1: no".into()));
        assert_eq!(at(line, "no sound `x`"), (2, 7, "no sound `x`".into()));
    }

    #[test]
    fn hashes_identify_statements() {
        let a = compile_one("label s:\n    \"one\"\n    \"two\"\n");
        let b = compile_one("label s:\n    \"new line\"\n    \"one\"\n    \"two\"\n");
        let (ha, hb) = (&a.labels["s"].stmts, &b.labels["s"].stmts);
        assert_eq!(ha[1].hash, hb[2].hash, "same text, same hash, wherever it moved");
        assert_ne!(ha[0].hash, hb[0].hash);
    }

    #[test]
    fn resolves_names_with_suggestions() {
        let e = errors(
            "define mila = 1\nlabel start:\n    jump cafe_tak\n    mlia \"hi\"\n    stranger \"hi\"\nlabel cafe_talk:\n    \"x\"\n",
        );
        assert!(
            e.contains("t.kulisa:3:10: error: unknown label `cafe_tak`; did you mean `cafe_talk`?"),
            "{e}"
        );
        assert!(e.contains("unknown character `mlia`; did you mean `mila`?"), "{e}");
        assert!(e.contains("unknown character `stranger`; define it first"), "{e}");
    }

    #[test]
    fn reports_duplicates_across_files() {
        let e = compile(&[
            ("a.kulisa", "label start:\n    \"a\"\n"),
            ("b.kulisa", "label start:\n    \"b\"\ndefault x = 1\ndefault x = 2\n"),
        ])
        .unwrap_err()
        .to_string();
        assert!(e.contains("b.kulisa:1:1: error: label `start` is already defined at a.kulisa:1"), "{e}");
        assert!(e.contains("`x` is already defined at b.kulisa:3"), "{e}");
    }

    #[test]
    fn collects_defines_defaults_and_init() {
        let p = compile_one("define a = 1\ndefault b = a + 1\nlua:\n    print(1)\nlabel s:\n    $ b += 1\n");
        assert_eq!(p.defines[0].0, "a");
        assert_eq!(p.chunk(p.defaults[0].1).source, "a + 1");
        assert_eq!(p.chunk(p.init[0]).kind, ChunkKind::Stmt);
        assert!(matches!(p.labels["s"].ops[0], Op::Exec(_)));
    }

    #[test]
    fn defines_come_after_the_defines_they_use() {
        let p = compile(&[
            ("a.kulisa", "define echo = Character(mila.name .. \" (echo)\", { kind = mila })\ndefine cycle_a = cycle_b\n"),
            ("b.kulisa", "define x = \"mila\"\ndefine cycle_b = cycle_a\ndefine mila = Character(\"Mila\")\n"),
        ])
        .unwrap();
        let order: Vec<&str> = p.defines.iter().map(|(n, _)| n.as_str()).collect();
        // A string or a field with a define's name is no use of it; a cycle keeps file order.
        assert_eq!(order, ["x", "mila", "echo", "cycle_a", "cycle_b"]);
        assert_eq!(names_used("a.b .. c[\"d\"] .. 'e'"), ["a", "c"]);
    }
}
