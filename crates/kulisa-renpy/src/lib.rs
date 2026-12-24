//! Imports Ren'Py projects: `.rpy` scripts become `.kulisa` stories (labels, dialogue,
//! menus, conditions, jumps and calls, scene/show/hide/with and their animations, music and
//! sound, simple `$` lines), images are renamed the way Ren'Py names them, and everything that
//! could not be converted is listed in notes (and left in the story as comments).
//!
//! Screens, styles and Python blocks are Ren'Py's own; Kulisa games do those in Luau, so they are
//! reported rather than translated.

mod atl;
mod expr;
mod layered;
mod look;
mod menu;
mod text;
mod transitions;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use atl::{Source, Steps};
use expr::quote;

/// Something the import changed, approximated or left out.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub file: String,
    pub line: usize,
    pub message: String,
}

/// What `options.rpy` and `gui.rpy` say about the game.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameInfo {
    pub title: Option<String>,
    pub version: Option<String>,
    /// `gui.init(width, height)`.
    pub size: Option<(u32, u32)>,
    /// `config.window_icon`: the game's icon, a path in the game.
    pub icon: Option<String>,
    /// `gui.main_menu_background`: a path in the game.
    pub menu_background: Option<String>,
}

/// One logical line: continuation lines joined, the trailing comment removed.
#[derive(Clone, Debug)]
struct Line {
    no: usize,
    indent: usize,
    text: String,
}

impl Line {
    fn is_comment(&self) -> bool {
        self.text.starts_with('#')
    }
}

/// Splits source into logical lines (brackets and triple-quoted strings span lines).
fn logical_lines(src: &str) -> Vec<Line> {
    // Editors on Windows often save a byte order mark; it is not part of the first line.
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let mut out = Vec::new();
    let mut buf = String::new();
    let (mut start, mut indent) = (0, 0);
    let mut depth = 0i32;
    let mut in_str: Option<(char, bool)> = None;
    for (n, raw) in src.lines().enumerate() {
        let raw = raw.replace('\t', "    ");
        let continuing = !buf.is_empty();
        // Inside a triple-quoted string the line break is part of the text.
        let joiner = if in_str.is_some_and(|(_, t)| t) { '\n' } else { ' ' };
        if !continuing {
            if raw.trim().is_empty() {
                continue;
            }
            start = n + 1;
            indent = raw.len() - raw.trim_start().len();
            if raw.trim_start().starts_with('#') {
                out.push(Line { no: start, indent, text: raw.trim().to_string() });
                continue;
            }
        }
        let chars: Vec<char> = raw.chars().collect();
        let mut i = 0;
        let mut piece = String::new();
        while i < chars.len() {
            let c = chars[i];
            if let Some((q, triple)) = in_str {
                piece.push(c);
                if c == '\\' {
                    if let Some(&n) = chars.get(i + 1) {
                        piece.push(n);
                    }
                    i += 2;
                    continue;
                }
                if c == q && (!triple || (chars.get(i + 1) == Some(&q) && chars.get(i + 2) == Some(&q))) {
                    if triple {
                        piece.push(q);
                        piece.push(q);
                        i += 2;
                    }
                    in_str = None;
                }
                i += 1;
                continue;
            }
            match c {
                '#' => break,
                '"' | '\'' => {
                    let triple = chars.get(i + 1) == Some(&c) && chars.get(i + 2) == Some(&c);
                    in_str = Some((c, triple));
                    piece.push(c);
                    if triple {
                        piece.push(c);
                        piece.push(c);
                        i += 2;
                    }
                }
                '(' | '[' | '{' => {
                    depth += 1;
                    piece.push(c);
                }
                ')' | ']' | '}' => {
                    depth -= 1;
                    piece.push(c);
                }
                c => piece.push(c),
            }
            i += 1;
        }
        let piece = piece.trim_end();
        let (piece, backslash) = match piece.strip_suffix('\\') {
            Some(p) if in_str.is_none() => (p, true),
            _ => (piece, false),
        };
        if continuing {
            buf.push(joiner);
            buf.push_str(piece.trim_start());
        } else {
            buf.push_str(piece.trim_start());
        }
        // A one-line string left open (an error in Ren'Py too) ends with its line.
        if in_str.is_some_and(|(_, t)| !t) {
            in_str = None;
        }
        if depth <= 0 && in_str.is_none() && !backslash {
            if !buf.trim().is_empty() {
                out.push(Line { no: start, indent, text: std::mem::take(&mut buf).trim().to_string() });
            }
            buf.clear();
            depth = 0;
        }
    }
    if !buf.trim().is_empty() {
        out.push(Line { no: start, indent, text: buf.trim().to_string() });
    }
    out
}

/// The end of the block that line `i` opens: the following lines indented further (comments
/// count as part of it).
fn block_end(lines: &[Line], i: usize, end: usize) -> usize {
    // A comment opens nothing, whatever its indentation.
    if lines[i].is_comment() {
        return i + 1;
    }
    let mut j = i + 1;
    while j < end && (lines[j].indent > lines[i].indent || lines[j].is_comment()) {
        j += 1;
    }
    // Comments right after the block belong to what follows.
    while j > i + 1 && lines[j - 1].is_comment() && lines[j - 1].indent <= lines[i].indent {
        j -= 1;
    }
    j
}

/// The first word and the rest.
fn first_word(s: &str) -> (&str, &str) {
    let end = s.find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.')).unwrap_or(s.len());
    (&s[..end], s[end..].trim_start())
}

/// `name = value` or `name += value` in any statement (`default`, `define`, `$` or Python): the
/// name, and the value, which is empty when it only changes what was there.
fn assignment(t: &str) -> Option<(&str, &str)> {
    let t = ["default ", "define ", "$"].iter().find_map(|k| t.strip_prefix(k)).unwrap_or(t);
    // `define -2 x = 1` has a priority first.
    let t = t.trim_start_matches(|c: char| c == '-' || c.is_ascii_digit() || c == ' ');
    let (name, rest) = t.split_at(t.find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.'))?);
    let rest = rest.trim_start();
    let value = rest.trim_start_matches(['+', '-', '*', '/', '%', '|', '&', '^']).strip_prefix('=')?;
    let changes = !rest.starts_with('=');
    (!name.is_empty() && !value.starts_with('='))
        .then(|| (name.strip_prefix("store.").unwrap_or(name), if changes { "" } else { value }))
}

fn is_ident(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Words up to the first keyword in `stops`.
fn words_until<'a>(s: &'a str, stops: &[&str]) -> (Vec<&'a str>, Vec<&'a str>) {
    let all: Vec<&str> = s.split_whitespace().collect();
    let at = all.iter().position(|w| stops.contains(w)).unwrap_or(all.len());
    (all[..at].to_vec(), all[at..].to_vec())
}

/// Statements that end a label without a block (Ren'Py runs on through the rest).
const TOP_LEVEL: &[&str] = &[
    "label",
    "define",
    "default",
    "image",
    "init",
    "python",
    "screen",
    "transform",
    "style",
    "layeredimage",
    "translate",
    "testcase",
];

/// Ren'Py statement keywords: a line starting with one is never a say line.
const STATEMENTS: &[&str] = &[
    "label", "jump", "call", "return", "pass", "menu", "if", "elif", "else", "while", "scene", "show",
    "hide", "with", "play", "queue", "stop", "voice", "pause", "window", "nvl", "define", "default", "image",
    "python", "init",
];

/// The story language's keywords, which cannot name anything (kept in step with
/// `kulisa_story::ast::KEYWORDS` by a test; this crate has no engine dependencies).
const KULISA_KEYWORDS: &[&str] = &[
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

fn custom_note(kw: &str) -> String {
    format!(
        "`{kw}` is not a Ren'Py statement (the game defines it in Python); the script inside its blocks \
         was converted as if the line were not there"
    )
}

/// `["a b", 'c d']`: the strings of a list that holds nothing else.
fn string_list(value: &str) -> Option<Vec<String>> {
    let toks = expr::tokenize(value.split('#').next().unwrap_or(value)).ok()?;
    let [expr::Tok::Open('['), inner @ .., expr::Tok::Close(']')] = toks.as_slice() else { return None };
    let mut out = Vec::new();
    for t in inner {
        match t {
            expr::Tok::Str(s) => out.push(s.clone()),
            expr::Tok::Comma => {}
            _ => return None,
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Converts Ren'Py scripts one file at a time, after [`Converter::prescan`] has seen all of
/// them (audio names, character images and game info can be defined in any file).
#[derive(Default)]
pub struct Converter {
    pub notes: Vec<Note>,
    pub info: GameInfo,
    /// Image statements with a file: (image name, path in the game, file, line).
    pub images: Vec<(String, String, String, usize)>,
    /// Images that stand for another image by name (a composite's base): (image name, the
    /// image it shows, file, line).
    aliases: Vec<(String, String, String, usize)>,
    /// `layeredimage`s, laid out as layer folders by `import`.
    layered: Vec<layered::Layered>,
    /// Tags whose side image is their layered image (`image side eileen = LayeredImageProxy("eileen")`).
    side_images: Vec<String>,
    /// Audio files the stories play, as written there.
    pub audio: BTreeSet<String>,
    /// Every file of the game folder (game-relative), to find audio by Ren'Py's rules.
    pub files: BTreeSet<String>,
    audio_names: BTreeMap<String, String>,
    char_images: BTreeMap<String, String>,
    /// Characters without a name (`Character(None, ...)`): their lines become narration.
    nameless: BTreeSet<String>,
    /// Speakers given as strings (`"Sylvie" "Hi"`): display name -> generated character.
    speakers: BTreeMap<String, String>,
    /// Characters' display names (`define e = Character("Eileen")`), with `kind=` followed.
    char_names: BTreeMap<String, String>,
    char_kinds: BTreeMap<String, String>,
    /// Names the story defines (`define`) and keeps as variables (`default`).
    defined: BTreeSet<String>,
    defaulted: BTreeSet<String>,
    /// Every name a `define` or `default` of the game binds (from the prescan).
    bound: BTreeSet<String>,
    /// What animations and transitions can use of the game.
    scope: atl::Scope,
    /// `config.screen_width` and `config.screen_height`, how games without `gui.init` say it.
    screen: (Option<u32>, Option<u32>),
    /// `config.transitions` for what the story says after `with`: name -> Luau.
    transitions: BTreeMap<String, String>,
    /// The images that those follow, and where the first one is: path in the game -> (file, line).
    masks: BTreeMap<String, (String, usize)>,
    /// The game's `transform`s that the story names, and those whose steps it has.
    used_transforms: BTreeSet<String>,
    inlined: BTreeSet<String>,
    /// How the animated images move: name -> the lines of their block.
    moving_images: BTreeMap<String, Vec<Line>>,
    /// The moving images on stage: tag -> name, and what it changes.
    moved: BTreeMap<String, (String, BTreeSet<&'static str>)>,
    /// Loops that play on top of other movements, for `animate`: name -> steps.
    loops: BTreeMap<String, Vec<String>>,
    /// The ones on stage: tag -> name, and the image that moves like that by itself.
    on_top: BTreeMap<String, (String, Option<String>)>,
    /// A `with None` at this indent: what changed so far is there before the next change.
    shown_at_once: Option<usize>,
    /// Images that show others one after another.
    frames: BTreeMap<String, Frames>,
    /// Images that are only a color.
    solids: BTreeMap<String, String>,
    /// `define`s whose value is a list of plain strings: name -> the strings.
    string_lists: BTreeMap<String, Vec<String>>,
    /// `define`/`default` names bound to a string or None.
    values: BTreeMap<String, Option<String>>,
    /// Which names only ever hold True, False or None (from the prescan).
    flags: expr::Flags,
    /// Speakers the say lines use: name -> (file, line) of the first use.
    used_speakers: BTreeMap<String, (String, usize)>,
    /// Notes that repeat in one file, given once with a count: message -> (first line, count).
    tallies: BTreeMap<String, (usize, usize)>,
    /// The indentation of the current label's statements: labels and named menus found there
    /// become labels of their own.
    label_body: Option<usize>,
    /// The last global label: Ren'Py's local labels (`label .x`) belong to it.
    global_label: Option<String>,
    file: String,
    out: Vec<String>,
    hoisted: Vec<String>,
    last_speaker: Option<String>,
}

/// An image that shows others one after another, as `config.frames` has it.
#[derive(Clone, Debug)]
struct Frames {
    /// Name, seconds, and how long it takes to appear.
    list: Vec<(String, f64, f64)>,
    again: bool,
    file: String,
    line: usize,
}

impl Converter {
    pub fn new(files: BTreeSet<String>) -> Self {
        Self { files, ..Default::default() }
    }

    fn note(&mut self, line: usize, message: impl Into<String>) {
        self.notes.push(Note { file: self.file.clone(), line, message: message.into() });
    }

    /// A note that may repeat many times in a file (every style of a generated `screens.rpy`):
    /// reported once, with the count and the first line.
    fn tally(&mut self, line: usize, message: impl Into<String>) {
        let e = self.tallies.entry(message.into()).or_insert((line, 0));
        e.1 += 1;
    }

    fn flush_tallies(&mut self) {
        for (message, (line, count)) in std::mem::take(&mut self.tallies) {
            let message =
                if count > 1 { format!("{message} ({count} times; this is the first)") } else { message };
            self.note(line, message);
        }
    }

    fn push(&mut self, indent: usize, text: impl AsRef<str>) {
        let pad = " ".repeat(indent);
        let text = text.as_ref();
        if let Some(at) = self.shown_at_once {
            let word = first_word(text).0;
            if at == indent && ["show", "scene", "hide", "animate"].contains(&word) {
                self.out.push(format!("{pad}with none"));
            }
            if !["play", "stop", "#", "$"].contains(&word) {
                self.shown_at_once = None;
            }
        }
        // A comment of a statement that spanned lines (a `"""` string): every line stays one.
        if text.starts_with('#') && text.contains('\n') {
            for (k, l) in text.lines().enumerate() {
                self.out.push(if k == 0 { format!("{pad}{l}") } else { format!("{pad}#    {l}") });
            }
            return;
        }
        self.out.push(format!("{pad}{text}"));
    }

    /// Leaves an unconverted line in the story as a comment.
    fn comment_out(&mut self, indent: usize, line: &Line, why: &str) {
        self.note(line.no, format!("{why}: `{}`", line.text.lines().next().unwrap_or("")));
        self.push(indent, format!("# Ren'Py: {}", line.text.replace('\n', " ")));
    }

    /// What animations can use of the lines from `i` on: transforms, animated images, easings and
    /// functions.
    fn prescan_movement(&mut self, lines: &[Line], i: usize) {
        let (t, line) = (lines[i].text.as_str(), lines[i].no);
        let block = || lines[i + 1..block_end(lines, i, lines.len())].to_vec();
        if let Some(head) = t.strip_prefix("transform ") {
            self.scope.add_transform(head, &block(), &self.file, line);
        } else if let Some(head) = t.strip_prefix("def ") {
            self.scope.add_function(head, &block());
            if i > 0 && lines[i - 1].text.starts_with("@renpy.atl_warper") {
                self.scope.warpers.extend(head.split('(').next().map(|n| n.trim().to_string()));
            }
        } else if let Some(rest) = t.strip_prefix("image ") {
            let (name, moves) = match (rest.split_once('='), rest.strip_suffix(':')) {
                (_, Some(name)) if !name.contains(['=', '"', '\'']) => (name, block()),
                (Some((name, value)), _)
                    if ["Transform(", "At("].iter().any(|f| value.trim().starts_with(f)) =>
                {
                    (name, vec![Line { no: line, indent: 0, text: value.trim().to_string() }])
                }
                _ => return,
            };
            self.moving_images.insert(name.split_whitespace().collect::<Vec<_>>().join(" "), moves);
        } else if let Some(args) = t.split_once("define.move_transitions(").map(|(_, args)| args) {
            let toks = expr::tokenize(args).unwrap_or_default();
            let family = transitions::family(&self.scope, &atl::arguments(&toks));
            self.scope.families.extend(family);
        } else if let Some((name, value)) = assignment(t).filter(|(_, v)| !v.is_empty()) {
            let value = value.trim();
            // Of Python, only what makes places and transitions.
            let class = value.split('(').next().unwrap_or("");
            let made = ["Position", "Transform"].contains(&class) || transitions::CLASSES.contains(&class);
            if t.starts_with("define ") || t.starts_with("default ") || made {
                self.scope.add_define(name, value, &self.file, line);
            }
            match (name, value.parse()) {
                ("config.screen_width", Ok(w)) => self.screen.0 = Some(w),
                ("config.screen_height", Ok(h)) => self.screen.1 = Some(h),
                _ => {}
            }
        }
    }

    /// Reads what any file can define for the others: `define audio.x`, characters' image
    /// tags, `config.name`, `config.version`, `gui.init`, transforms, transitions and what each
    /// name is ever given.
    pub fn prescan(&mut self, src: &str) {
        let lines = logical_lines(src);
        for (i, line) in lines.iter().enumerate() {
            let t = line.text.as_str();
            if let Some((name, value)) = assignment(t) {
                self.flags.assign(name, value);
            }
            self.prescan_movement(&lines, i);
            if let Some(rest) = t.strip_prefix("define ").or_else(|| t.strip_prefix("default ")) {
                let rest = rest.trim_start_matches(|c: char| c == '-' || c.is_ascii_digit()).trim();
                if let Some((name, value)) = rest.split_once('=') {
                    self.bound.insert(name.trim().to_string());
                    // Plain strings and None, for layered images' `if` layers.
                    let value = match expr::tokenize(value.trim()).ok().as_deref() {
                        Some([expr::Tok::Str(s)]) => Some(Some(s.clone())),
                        Some([expr::Tok::Ident(n)]) if n == "None" => Some(None),
                        _ => None,
                    };
                    if let Some(value) = value {
                        self.values.insert(name.trim().to_string(), value);
                    }
                }
            }
            if let Some(rest) = t.strip_prefix("define ") {
                let rest = rest.trim_start_matches(|c: char| c == '-' || c.is_ascii_digit()).trim();
                let Some((name, value)) = rest.split_once('=') else { continue };
                let (name, value) = (name.trim(), value.trim());
                let string = || {
                    expr::tokenize(value).ok().and_then(|t| {
                        t.into_iter().find_map(|t| if let expr::Tok::Str(s) = t { Some(s) } else { None })
                    })
                };
                if let Some(list) = string_list(value)
                    && is_ident(name)
                {
                    self.string_lists.insert(name.to_string(), list);
                }
                match name {
                    "config.name" => self.info.title = string(),
                    "config.version" => self.info.version = string(),
                    "config.window_icon" => self.info.icon = string(),
                    "gui.main_menu_background" => self.info.menu_background = string(),
                    n if n.starts_with("audio.") => {
                        if let Some(file) = string() {
                            self.audio_names.insert(n["audio.".len()..].to_string(), file);
                        }
                    }
                    n if is_ident(n) && value.starts_with("Character") => {
                        let toks = expr::tokenize(value).unwrap_or_default();
                        // `Character(None, ...)` speaks without a name: narration.
                        if toks.get(2) == Some(&expr::Tok::Ident("None".into())) {
                            self.nameless.insert(n.to_string());
                        }
                        // The name: `Character("Eileen")` or `Character(_("Eileen"))`.
                        let name = match &toks[..toks.len().min(6)] {
                            [_, _, expr::Tok::Str(s), ..] => Some(s.clone()),
                            [_, _, expr::Tok::Ident(u), expr::Tok::Open('('), expr::Tok::Str(s), ..]
                                if u == "_" =>
                            {
                                Some(s.clone())
                            }
                            _ => None,
                        };
                        if let Some(name) = name {
                            self.char_names.insert(n.to_string(), name);
                        }
                        for w in toks.windows(3) {
                            if let [expr::Tok::Ident(k), expr::Tok::Op(eq), expr::Tok::Str(img)] = w
                                && k == "image"
                                && eq == "="
                            {
                                self.char_images.insert(n.to_string(), img.clone());
                            }
                            if let [expr::Tok::Ident(k), expr::Tok::Op(eq), expr::Tok::Ident(kind)] = w
                                && k == "kind"
                                && eq == "="
                            {
                                self.char_kinds.insert(n.to_string(), kind.clone());
                            }
                        }
                    }
                    _ => {}
                }
            }
            if let Some(args) = t.strip_prefix("gui.init(").or_else(|| t.strip_prefix("$ gui.init(")) {
                let nums: Vec<u32> = args.split([',', ')']).filter_map(|n| n.trim().parse().ok()).collect();
                if let [w, h, ..] = nums[..] {
                    self.info.size = Some((w, h));
                }
            }
        }
        if let (None, (Some(w), Some(h))) = (self.info.size, self.screen) {
            self.info.size = Some((w, h));
        }
        if let Some((w, h)) = self.info.size {
            self.scope.size = (w.into(), h.into());
        }
    }

    /// Converts one `.rpy` file; returns the `.kulisa` source.
    pub fn convert(&mut self, file: &str, src: &str) -> String {
        self.file = file.to_string();
        self.out.clear();
        self.hoisted.clear();
        let lines = logical_lines(src);
        self.label_body = None;
        self.global_label = None;
        self.root(&lines, 0, lines.len(), 0);
        self.flush_tallies();
        let mut out = std::mem::take(&mut self.hoisted);
        if !out.is_empty() {
            out.push(String::new());
        }
        out.append(&mut self.out);
        let mut text = out.join("\n");
        text.push('\n');
        text
    }

    /// A character's display name, following `kind=` to the character it copies.
    fn display_name(&self, who: &str) -> Option<String> {
        let mut who = who.to_string();
        for _ in 0..8 {
            if let Some(n) = self.char_names.get(&who) {
                return Some(n.clone());
            }
            who = self.char_kinds.get(&who)?.clone();
        }
        None
    }

    /// The characters the story needs that no converted `define` gives (if any; a story file
    /// of their own): speakers named with strings, and speakers whose `define` could not be
    /// converted or that the game sets in Python.
    pub fn speakers_file(&mut self) -> Option<String> {
        let mut out = String::new();
        if !self.speakers.is_empty() {
            out.push_str("# Speakers the Ren'Py script named with strings.\n");
            for (name, id) in &self.speakers {
                out.push_str(&format!("define {id} = Character({})\n", quote(name)));
            }
        }
        let missing: Vec<(String, (String, usize))> = self
            .used_speakers
            .iter()
            .filter(|(w, _)| !self.defined.contains(*w))
            .map(|(w, at)| (w.clone(), at.clone()))
            .collect();
        let mut header = false;
        for (who, (file, line)) in missing {
            self.file = file;
            if self.defaulted.contains(&who) {
                self.note(
                    line,
                    format!(
                        "speaker `{who}` is a variable; Kulisa speakers are `define`d characters, so pick one per line"
                    ),
                );
                continue;
            }
            let name = self.display_name(&who);
            let shown = name.clone().unwrap_or_else(|| who.clone());
            self.note(
                line,
                format!(
                    "speaker `{who}` has no `define` the import could convert (it may be set in Python); \
                     it became `Character({})` in story/speakers.kulisa",
                    quote(&shown)
                ),
            );
            if !header {
                out.push_str("# Speakers the import could not find a `define` for: check their names.\n");
                header = true;
            }
            out.push_str(&format!("define {who} = Character({})\n", quote(&shown)));
        }
        (!out.is_empty()).then_some(out)
    }

    fn root(&mut self, lines: &[Line], start: usize, end: usize, indent: usize) {
        // Ren'Py runs on from the end of a label into the next one; a Kulisa label returns.
        // A label that ends without a `jump` or `return` gets a `jump` to the next label.
        let mut open: Option<usize> = None;
        let mut i = start;
        while i < end {
            let mut next = block_end(lines, i, end);
            let label = match first_word(&lines[i].text) {
                ("label", rest) => self.label_name(rest.split(['(', ':', ' ']).next().unwrap_or("")),
                _ => None,
            };
            // A label without a block: Ren'Py runs on through the statements after it, up to
            // the next label or definition.
            if label.is_some() && next == i + 1 {
                let at = lines[i].indent;
                while next < end
                    && !(lines[next].indent <= at && TOP_LEVEL.contains(&first_word(&lines[next].text).0))
                {
                    next = block_end(lines, next, end);
                }
            }
            if let (Some(name), Some(at)) = (&label, open.take()) {
                self.out.insert(at, format!("{}jump {name}", " ".repeat(indent + 4)));
            }
            self.root_statement(lines, i, next, indent);
            if label.is_some() && self.ends_open(indent + 4) {
                open = Some(self.out.len());
            }
            i = next;
        }
    }

    /// Whether the label just converted can run off its end (its last statement at `indent`
    /// is not a `jump` or `return`).
    fn ends_open(&self, indent: usize) -> bool {
        let last = self.out.iter().rev().find(|l| {
            let t = l.trim_start();
            !t.is_empty() && !t.starts_with('#') && l.len() - t.len() <= indent
        });
        match last {
            Some(l) if l.len() - l.trim_start().len() == indent => {
                let t = l.trim();
                !(t == "return" || t.starts_with("jump "))
            }
            _ => true,
        }
    }

    fn root_statement(&mut self, lines: &[Line], i: usize, next: usize, indent: usize) {
        let line = &lines[i];
        let t = line.text.as_str();
        if line.is_comment() {
            self.push(indent, t);
            return;
        }
        let (kw, rest) = first_word(t);
        match kw {
            "label" => {
                let raw = rest.split(['(', ':', ' ']).next().unwrap_or("").trim();
                let Some(name) = self.label_name(raw) else {
                    self.comment_out(indent, line, "unusual label");
                    return;
                };
                if !raw.starts_with('.') {
                    self.global_label = Some(name.clone());
                }
                if rest.contains('(') {
                    self.note(line.no, format!("label `{name}`: parameters were dropped"));
                }
                if !self.out.is_empty() && self.out.last().is_some_and(|l| !l.is_empty()) {
                    self.out.push(String::new());
                }
                self.push(indent, format!("label {name}:"));
                self.last_speaker = None;
                self.moved.clear();
                self.label_body = Some(indent + 4);
                if !self.body(lines, i + 1, next, indent + 4) {
                    self.push(indent + 4, "pass");
                }
                self.label_body = None;
            }
            "define" | "default" => {
                let stmt = self.binding(kw, rest, line);
                if let Some(s) = stmt {
                    self.push(indent, s);
                }
            }
            "image" => self.image(lines, i, next, rest),
            "init" => {
                if t.contains("python") {
                    self.init_python(lines, i, next, indent);
                } else if t.ends_with(':') {
                    // `init:` only orders definitions; its contents are ordinary statements.
                    self.root(lines, i + 1, next, indent);
                }
            }
            "python" => self.python_comment(lines, i, next, indent, "Python code is not converted"),
            // Styles come by the hundred in Ren'Py's generated files: one note says it all.
            "style" => {
                self.tally(line.no, "styles were left out: Kulisa templates style their screens in Luau")
            }
            "layeredimage" => {
                let tag = rest.trim_end_matches(':').trim();
                let li = layered::parse(tag, &self.file, line.no, &lines[i + 1..next], &self.values);
                self.layered.push(li);
            }
            "screen" | "translate" | "testcase" => {
                let what = rest.split([':', '(', ' ']).next().unwrap_or("");
                self.note(
                    line.no,
                    format!("{kw} `{what}` was left out: Kulisa games build screens and styles in Luau"),
                );
            }
            // Those that the story uses are in a file of their own (`movement_file`).
            "transform" => {}
            _ if self.custom_block(lines, i, next) => {
                self.tally(line.no, custom_note(kw));
                self.root(lines, i + 1, next, indent);
            }
            _ => self.comment_out(indent, line, "not converted at the top level"),
        }
    }

    /// A statement the game defines itself (a creator-defined statement, like the Ren'Py
    /// tutorial's `example:`) that opens a block: the block is converted as ordinary script.
    fn custom_block(&self, lines: &[Line], i: usize, next: usize) -> bool {
        let t = lines[i].text.as_str();
        let (kw, rest) = first_word(t);
        next > i + 1
            && t.ends_with(':')
            && is_ident(kw)
            && !rest.starts_with(['"', '\'', '=', '('])
            && !STATEMENTS.contains(&kw)
            && !["for", "try", "def", "class", "with", "screen", "transform", "style"].contains(&kw)
    }

    /// `define`/`default` lines; Ren'Py's own settings (`config.`, `gui.`, ...) are skipped.
    fn binding(&mut self, kw: &str, rest: &str, line: &Line) -> Option<String> {
        let rest = rest.trim_start_matches(|c: char| c == '-' || c.is_ascii_digit()).trim();
        let Some((name, value)) = rest.split_once('=') else {
            self.comment_out(0, line, "not converted");
            return None;
        };
        let (name, value) = (name.trim(), value.trim());
        if self.is_movement(name, value) {
            return None;
        }
        // Data kept across playthroughs: the story's own `persistent` table.
        if kw == "default" && name.strip_prefix("persistent.").is_some_and(is_ident) {
            return match expr::expr(value, &self.flags) {
                Ok(v) => Some(format!("default {name} = {v}")),
                Err(e) => {
                    self.note(line.no, format!("`default {name}`: {e}; it is left as a comment"));
                    Some(format!("# Ren'Py: {}", line.text))
                }
            };
        }
        if name.contains('.') {
            let quiet = ["config.", "gui.", "build.", "style.", "audio.", "_game_menu", "preferences."]
                .iter()
                .any(|p| name.starts_with(p));
            if !quiet {
                self.note(line.no, format!("`{kw} {name}` was left out (only plain names are converted)"));
            }
            return None;
        }
        if !is_ident(name) {
            self.comment_out(0, line, "not converted");
            return None;
        }
        if KULISA_KEYWORDS.contains(&name) {
            self.note(
                line.no,
                format!("`{kw} {name}` was left out: `{name}` is a Kulisa statement keyword (in Ren'Py it changes how `{name}` works)"),
            );
            return Some(format!("# Ren'Py: {}", line.text));
        }
        if kw == "default" {
            self.defaulted.insert(name.to_string());
        }
        // `Character(kind=e)` copies another character, name included.
        let value = match self.char_kinds.get(name).filter(|_| !self.char_names.contains_key(name)) {
            Some(kind)
                if value.starts_with("Character(")
                    && value["Character(".len()..].trim_start().starts_with("kind") =>
            {
                let args = &value["Character(".len()..];
                if kind == "nvl" || kind == "adv" {
                    // Ren'Py's own nameless characters (NVL mode shows as the text box here).
                    let rest = args.split_once(',').map_or(")", |(_, r)| r).trim_start();
                    if rest.starts_with(')') {
                        "Character(None)".to_string()
                    } else {
                        format!("Character(None, {rest}")
                    }
                } else {
                    format!("Character({kind}.name, {args}")
                }
            }
            _ => value.to_string(),
        };
        match expr::expr(&value, &self.flags) {
            Ok(v) => {
                if kw == "define" {
                    self.defined.insert(name.to_string());
                }
                Some(format!("{kw} {name} = {v}"))
            }
            Err(e) => {
                self.note(line.no, format!("`{kw} {name}`: {e}; it is left as a comment"));
                Some(format!("# Ren'Py: {}", line.text))
            }
        }
    }

    /// Whether a value is a place or a transition: those go where the story names them.
    fn is_movement(&self, name: &str, value: &str) -> bool {
        self.scope.transforms.contains_key(name)
            || expr::tokenize(value).is_ok_and(|toks| transitions::resolve(&self.scope, &toks).is_some())
    }

    fn image(&mut self, lines: &[Line], i: usize, next: usize, rest: &str) {
        let line = &lines[i];
        let (name, value) = match rest.split_once('=') {
            Some((name, value)) => (name, value.trim()),
            None => (rest.trim_end_matches(':'), ""),
        };
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let block = lines[i + 1..next].to_vec();
        let moves = if value.is_empty() { Some(block) } else { self.moving_images.get(&name).cloned() };
        if let Some(moves) = moves {
            self.animated_image(&name, &moves, line.no);
            return;
        }
        match expr::tokenize(value).as_deref() {
            Ok([expr::Tok::Str(picture)]) => self.picture(&name, picture, line.no),
            Ok([expr::Tok::Ident(solid), expr::Tok::Open('('), expr::Tok::Str(color), ..])
                if solid == "Solid" =>
            {
                self.picture(&name, color, line.no);
            }
            // `Blink("open.png", "closed.png")` and other displayables made from files: the
            // first file stands still in their place.
            Ok([expr::Tok::Ident(f), expr::Tok::Open('('), expr::Tok::Str(path), ..])
                if IMAGE_EXTENSIONS.iter().any(|e| path.to_lowercase().ends_with(&format!(".{e}"))) =>
            {
                self.note(
                    line.no,
                    format!("image `{name}` = `{f}(...)` became its first image `{path}`, still"),
                );
                self.images.push((name, path.clone(), self.file.clone(), line.no));
            }
            // `Composite((w, h), (0, 0), "base", (x, y), ...)`: a picture put together from
            // parts, often a room plus decorations the game's state picks. The part at (0, 0)
            // stands in for it.
            Ok([expr::Tok::Ident(f), expr::Tok::Open('('), toks @ ..])
                if ["Composite", "LiveComposite"].contains(&f.as_str()) =>
            {
                let first = toks.iter().position(|t| matches!(t, expr::Tok::Str(_)));
                let at_origin = first.is_some_and(|k| {
                    k >= 6
                        && matches!(
                            &toks[k - 6..k],
                            [
                                expr::Tok::Open('('),
                                expr::Tok::Num(x),
                                expr::Tok::Comma,
                                expr::Tok::Num(y),
                                expr::Tok::Close(')'),
                                expr::Tok::Comma,
                            ] if x == "0" && y == "0"
                        )
                });
                match first.map(|k| &toks[k]) {
                    Some(expr::Tok::Str(part)) if at_origin => {
                        self.note(
                            line.no,
                            format!("image `{name}` = `{f}(...)` shows only its first part `{part}`; the other parts were left out"),
                        );
                        if IMAGE_EXTENSIONS.iter().any(|e| part.to_lowercase().ends_with(&format!(".{e}"))) {
                            self.images.push((name, part.clone(), self.file.clone(), line.no));
                        } else {
                            let of = part.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
                            self.aliases.push((name, of, self.file.clone(), line.no));
                        }
                    }
                    _ => self.note(line.no, format!("image `{name}` is not a plain file and was left out")),
                }
            }
            // A side image drawn from a layered image, in the speaker's looks.
            Ok([expr::Tok::Ident(f), expr::Tok::Open('('), expr::Tok::Str(tag), rest @ ..])
                if f == "LayeredImageProxy" && name == format!("side {tag}") =>
            {
                if !matches!(rest, [expr::Tok::Close(')')]) {
                    self.note(
                        line.no,
                        format!("image `{name}`: the transform given to `LayeredImageProxy` was left out"),
                    );
                }
                self.side_images.push(tag.clone());
            }
            _ => self.note(line.no, format!("image `{name}` is not a plain file and was left out")),
        }
    }

    /// An image that is a file, a color or another image.
    fn picture(&mut self, name: &str, picture: &str, line: usize) {
        if let Some(color) = menu::color_of(picture) {
            self.solids.insert(name.to_string(), color);
        } else if picture.contains('.') {
            self.images.push((name.to_string(), picture.to_string(), self.file.clone(), line));
        } else {
            let of = picture.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
            self.aliases.push((name.to_string(), of, self.file.clone(), line));
        }
    }

    /// `image eileen wave:` and a block. How it moves goes with the lines that show it.
    fn animated_image(&mut self, name: &str, moves: &[Line], line: usize) {
        let pictures = atl::pictures(&self.scope, moves);
        let steps = atl::steps(&self.scope, &[Source::Block(moves)]);
        // Where it stands is up to the lines that show it.
        let of_steps = steps.notes.iter().filter(|n| *n != atl::TURNS && !pictures.notes.contains(n));
        for n in pictures.notes.iter().chain(of_steps) {
            self.tally(line, n.clone());
        }
        self.inlined.extend(steps.inlined);
        match &pictures.list[..] {
            [] => self.note(line, format!("image `{name}` was left out: its pictures are made in Python")),
            [(one, _)] => self.picture(name, &one.image, line),
            several => {
                let mut list: Vec<(String, f64, f64)> = Vec::new();
                for (i, (p, time)) in several.iter().enumerate() {
                    let with = p.with.as_ref().and_then(|w| expr::tokenize(w).ok());
                    let fade =
                        with.and_then(|w| transitions::resolve(&self.scope, &w)).map_or(0.0, |t| t.time);
                    let before = several[..i].iter().position(|(other, _)| other.image == p.image);
                    let name = match self.image_of(&p.image).or(before.map(|n| list[n].0.clone())) {
                        Some(name) => name,
                        None => {
                            let own = format!("{name} {}", i + 1);
                            self.picture(&own, &p.image, line);
                            own
                        }
                    };
                    list.push((name, time.max(fade), fade));
                }
                let frames = Frames { list, again: pictures.again, file: self.file.clone(), line };
                self.frames.insert(name.to_string(), frames);
            }
        }
    }

    /// The name that a file under images/ has as an image, or an image named by its words.
    fn image_of(&self, picture: &str) -> Option<String> {
        if menu::color_of(picture).is_some() {
            return None;
        }
        if !picture.contains('.') {
            return Some(picture.split_whitespace().collect::<Vec<_>>().join(" "));
        }
        let path = [picture.to_string(), format!("images/{picture}")]
            .into_iter()
            .find(|p| self.files.contains(p))?;
        let stem =
            |p: &str| Some(p.strip_prefix("images/")?.rsplit('/').next()?.rsplit_once('.')?.0.to_lowercase());
        let name = stem(&path)?;
        // Of two files with that name, the first one has it.
        let first = self.files.iter().find(|f| stem(f).as_ref() == Some(&name));
        (first == Some(&path)).then_some(name)
    }

    /// An `init python:` block: its top-level assignments of plain names (`WORK = "work"`,
    /// `guide = eileen`) are the game's constants and become `define`s; everything else stays
    /// as comments. `hide` blocks and other stores keep their names to themselves.
    fn init_python(&mut self, lines: &[Line], i: usize, next: usize, indent: usize) {
        let header = &lines[i].text;
        let shared = !header.contains(" hide") && !header.contains(" in ") && !header.contains("early");
        let base = lines[i + 1..next].iter().find(|l| !l.is_comment()).map_or(0, |l| l.indent);
        let mut defines = 0;
        let mut rest = 0;
        self.push(indent, format!("# Ren'Py: {header}"));
        for l in &lines[i + 1..next] {
            if shared
                && !l.is_comment()
                && l.indent == base
                && let Some(def) = self.python_constant(&l.text)
            {
                self.push(indent, def);
                defines += 1;
                continue;
            }
            if !l.is_comment() {
                rest += 1;
            }
            let extra = l.indent.saturating_sub(lines[i].indent);
            self.push(indent, format!("#{}{}", " ".repeat(extra), l.text.replace('\n', " ")));
        }
        if defines == 0 {
            self.note(
                lines[i].no,
                format!("Python code is not converted: `{header}` ({} lines)", next - i - 1),
            );
        } else if rest > 0 {
            self.note(
                lines[i].no,
                format!("`{header}`: {defines} assignments became `define`s; the other {rest} lines are Python, left as comments"),
            );
        }
    }

    /// `NAME = value` in an `init python:` block as a `define`, if it converts and nothing
    /// else binds the name.
    fn python_constant(&mut self, line: &str) -> Option<String> {
        if assignment(line).is_some_and(|(name, value)| self.is_movement(name, value.trim())) {
            return None;
        }
        let luau = expr::statement(line, &self.flags).ok()?;
        let (name, value) = luau.split_once(" = ")?;
        if !is_ident(name)
            || KULISA_KEYWORDS.contains(&name)
            || self.bound.contains(name)
            || self.defined.contains(name)
        {
            return None;
        }
        self.defined.insert(name.to_string());
        Some(format!("define {name} = {value}"))
    }

    /// Keeps a Python block as comments.
    fn python_comment(&mut self, lines: &[Line], i: usize, next: usize, indent: usize, why: &str) {
        self.note(lines[i].no, format!("{why}: `{}` ({} lines)", lines[i].text, next - i - 1));
        self.push(indent, format!("# Ren'Py: {}", lines[i].text));
        for l in &lines[i + 1..next] {
            let extra = l.indent.saturating_sub(lines[i].indent);
            self.push(indent, format!("#{}{}", " ".repeat(extra), l.text.replace('\n', " ")));
        }
    }

    /// A block of story statements. Returns whether it produced any.
    fn body(&mut self, lines: &[Line], start: usize, end: usize, indent: usize) -> bool {
        let mut any = false;
        let mut i = start;
        while i < end {
            let next = block_end(lines, i, end);
            any |= self.statement(lines, i, next, indent);
            i = next;
        }
        any
    }

    /// One story statement (and its block). Returns whether it produced a statement.
    fn statement(&mut self, lines: &[Line], i: usize, next: usize, indent: usize) -> bool {
        let line = &lines[i];
        let t = line.text.as_str();
        if line.is_comment() {
            self.push(indent, t);
            return false;
        }
        let (kw, rest) = first_word(t);
        // A word followed by a string is a say line, whatever the word.
        let say_like =
            t.starts_with(['"', '\'']) || (rest.starts_with(['"', '\'']) && !STATEMENTS.contains(&kw));
        if !say_like {
            match kw {
                "label" => {
                    let name = rest.split(['(', ':', ' ']).next().unwrap_or("");
                    if self.split_label(name, rest.contains('('), line, indent) {
                        if !self.body(lines, i + 1, next, indent) {
                            self.push(indent, "pass");
                        }
                        return true;
                    }
                    self.note(
                        line.no,
                        format!(
                            "label `{name}` inside another label was flattened; jumps to it will not work"
                        ),
                    );
                    return self.body(lines, i + 1, next, indent);
                }
                "jump" | "call" => return self.jump(kw, rest, line, indent),
                "return" => {
                    if !rest.is_empty() {
                        self.note(line.no, "the value of `return` was dropped");
                    }
                    self.push(indent, "return");
                    return true;
                }
                "pass" => {
                    self.push(indent, "pass");
                    return true;
                }
                "menu" => return self.menu(lines, i, next, indent),
                "if" | "elif" => {
                    let cond = rest.trim_end_matches(':').trim();
                    match expr::condition(cond, &self.flags) {
                        Ok(c) => self.push(indent, format!("{kw} {c}:")),
                        Err(e) => {
                            self.note(
                                line.no,
                                format!("condition `{cond}`: {e}; the branch is skipped (`false`)"),
                            );
                            self.push(indent, format!("# Ren'Py: {t}"));
                            self.push(indent, format!("{kw} false:"));
                        }
                    }
                    if !self.body(lines, i + 1, next, indent + 4) {
                        self.push(indent + 4, "pass");
                    }
                    return true;
                }
                "else" => {
                    self.push(indent, "else:");
                    if !self.body(lines, i + 1, next, indent + 4) {
                        self.push(indent + 4, "pass");
                    }
                    return true;
                }
                "while" => {
                    self.python_comment(lines, i, next, indent, "`while` loops are not converted");
                    return false;
                }
                "scene" | "show" | "hide" => return self.stage(lines, i, next, indent),
                "with" => {
                    if rest == "None" {
                        self.shown_at_once = Some(indent);
                    }
                    let with = self.with(rest, line.no);
                    if let Some(with) = &with {
                        self.push(indent, with);
                    }
                    return with.is_some();
                }
                "camera" => {
                    self.comment_out(indent, line, "moving the `camera` was left out");
                    return false;
                }
                "play" | "queue" | "voice" | "stop" => return self.audio_statement(kw, rest, line, indent),
                "pause" => {
                    let secs = rest.split_whitespace().next();
                    match secs.and_then(|s| s.parse::<f32>().ok()) {
                        Some(s) => self.push(indent, format!("pause {s}")),
                        None => self.push(indent, "pause"),
                    }
                    return true;
                }
                "window" | "nvl" => {
                    self.note(
                        line.no,
                        format!("`{t}` was dropped (the template decides how the text box shows)"),
                    );
                    return false;
                }
                "define" | "default" => {
                    if let Some(s) = self.binding(kw, rest, line) {
                        self.hoisted.push(s);
                    }
                    return false;
                }
                "image" => {
                    self.image(lines, i, next, rest);
                    return false;
                }
                "python" | "init" => {
                    return self.python_block(lines, i, next, indent);
                }
                _ if self.custom_block(lines, i, next) => {
                    self.tally(line.no, custom_note(kw));
                    return self.body(lines, i + 1, next, indent);
                }
                _ => {}
            }
            if let Some(code) = t.strip_prefix('$') {
                return self.dollar(code.trim(), line, indent);
            }
        }
        self.say(line, indent, false)
    }

    /// The statement for a transition: `with NAME`, which `config.transitions` gets to know, or a
    /// `pause`. None for `with None`.
    fn with(&mut self, src: &str, line: usize) -> Option<String> {
        use expr::Tok;
        let toks = expr::tokenize(src).unwrap_or_default();
        match &toks[..] {
            [] => return None,
            [Tok::Ident(none)] if none == "None" => return None,
            [Tok::Ident(pause), Tok::Open('('), time @ .., Tok::Close(')')] if pause == "Pause" => {
                let time = self.scope.value(time).and_then(|v| v.number()).unwrap_or(0.0);
                return (time > 0.0).then(|| format!("pause {}", atl::num(time)));
            }
            _ => {}
        }
        let played = transitions::resolve(&self.scope, &toks).unwrap_or_else(transitions::unknown);
        let made_in_python = played.note.is_some();
        if let Some(note) = played.note {
            self.tally(line, format!("the transition `{src}` {note}"));
        }
        let mut name = transitions::name(&toks);
        if let Some(mask) = played.mask {
            self.masks.entry(mask).or_insert_with(|| (self.file.clone(), line));
        }
        // `Dissolve(0.5)` is the template's own.
        let its_own = played.luau.strip_prefix("config.transitions.").unwrap_or("");
        let call = matches!(toks[..], [Tok::Ident(_), Tok::Open('('), ..]);
        if call && !made_in_python && !its_own.is_empty() && !self.scope.defines.contains_key(its_own) {
            name = its_own.to_string();
        }
        if its_own != name {
            // Two that would have the same name.
            while self.transitions.get(&name).is_some_and(|other| *other != played.luau) {
                name.push('_');
            }
            self.transitions.insert(name.clone(), played.luau);
        }
        Some(format!("with {name}"))
    }

    /// A label inside a label (or a named menu, which is a label too) at the label's own level
    /// becomes a label of its own: the story falls into it as Ren'Py's does, and the statements
    /// after it follow it, which is what they do in Ren'Py. Returns false where that cannot be
    /// done (deeper in a block, or an unusual name).
    /// A Ren'Py label name as a Kulisa one: a local `.x` (of the last global label `g`) and
    /// `g.x` both become `g_x`.
    fn label_name(&self, name: &str) -> Option<String> {
        let name = name.trim();
        let full = match name.strip_prefix('.') {
            Some(local) => format!("{}_{local}", self.global_label.as_deref()?),
            None => name.replacen('.', "_", 1),
        };
        is_ident(&full).then_some(full)
    }

    fn split_label(&mut self, name: &str, args: bool, line: &Line, indent: usize) -> bool {
        if self.label_body != Some(indent) {
            return false;
        }
        let Some(full) = self.label_name(name) else { return false };
        if !name.starts_with('.') {
            self.global_label = Some(full.clone());
        }
        let name = full.as_str();
        if args {
            self.note(line.no, format!("label `{name}`: parameters were dropped"));
        }
        self.push(indent, format!("jump {name}"));
        self.out.push(String::new());
        self.push(indent - 4, format!("label {name}:"));
        self.last_speaker = None;
        self.moved.clear();
        self.on_top.clear();
        true
    }

    fn jump(&mut self, kw: &str, rest: &str, line: &Line, indent: usize) -> bool {
        let (words, _) = words_until(rest, &["from"]);
        let target = words.first().copied().unwrap_or("");
        if target == "expression" || target == "screen" {
            self.comment_out(indent, line, &format!("`{kw} {target}` is not converted"));
            return false;
        }
        let name = target.split('(').next().unwrap_or("");
        if target.contains('(') {
            self.note(line.no, format!("the arguments of `{kw} {name}` were dropped"));
        }
        let Some(name) = self.label_name(name) else {
            self.comment_out(indent, line, "not converted");
            return false;
        };
        self.push(indent, format!("{kw} {name}"));
        true
    }

    fn menu(&mut self, lines: &[Line], i: usize, next: usize, indent: usize) -> bool {
        let line = &lines[i];
        let header = line.text.trim_end_matches(':').trim();
        let mark = self.out.len();
        if header != "menu" {
            // `menu name:` is also a label, so choices can jump back to it.
            let rest = header["menu".len()..].trim();
            let name = rest.split('(').next().unwrap_or("").trim();
            let args = rest.contains('(');
            if !self.split_label(name, false, line, indent) {
                self.note(line.no, format!("`{header}`: the menu's name and arguments were dropped"));
            } else if args {
                self.note(line.no, format!("`{header}`: the menu's arguments were dropped"));
            }
        }
        self.push(indent, "menu:");
        let mut choices = 0;
        let mut j = i + 1;
        while j < next {
            let l = &lines[j];
            let end = block_end(lines, j, next);
            if l.is_comment() {
                self.push(indent + 4, &l.text);
            } else if l.text.starts_with("set ") {
                self.note(l.no, "the menu's `set` was dropped");
            } else if l.text.ends_with(':') {
                choices += self.choice(lines, j, end, indent + 4) as usize;
            } else {
                self.say(l, indent + 4, true);
            }
            j = end;
        }
        if choices == 0 {
            self.out.truncate(mark);
            self.comment_out(indent, line, "a menu without choices");
            return false;
        }
        true
    }

    fn choice(&mut self, lines: &[Line], i: usize, next: usize, indent: usize) -> bool {
        let line = &lines[i];
        let chars: Vec<char> = line.text.chars().collect();
        let Ok(Some((label, after))) = expr::string_at(&chars, 0) else {
            self.comment_out(indent, line, "not a menu choice");
            return false;
        };
        let rest: String = chars[after..].iter().collect();
        let rest = rest.trim().trim_end_matches(':').trim();
        // `"Choice" (args) if cond:`: arguments are dropped.
        let rest = if rest.starts_with('(') {
            self.note(line.no, "the arguments of a menu choice were dropped");
            rest.find(')').map_or("", |p| rest[p + 1..].trim())
        } else {
            rest
        };
        let (label, tag_notes) = text::say_text(&label);
        for n in tag_notes {
            self.note(line.no, n);
        }
        let guard = match rest.strip_prefix("if ") {
            Some(cond) => match expr::condition(cond, &self.flags) {
                Ok(c) => format!(" if {c}"),
                Err(e) => {
                    self.note(line.no, format!("choice condition `{cond}`: {e}; the choice always shows"));
                    String::new()
                }
            },
            None => String::new(),
        };
        self.push(indent, format!("{}{guard}:", quote(&label)));
        if !self.body(lines, i + 1, next, indent + 4) {
            self.push(indent + 4, "pass");
        }
        true
    }

    /// `scene`, `show` and `hide`. What moves the picture becomes steps: the animation of the image
    /// itself, what comes after `at`, and the block.
    fn stage(&mut self, lines: &[Line], i: usize, next: usize, indent: usize) -> bool {
        let (line, block) = (&lines[i], &lines[i + 1..next]);
        let (kw, rest) = first_word(&line.text);
        let words = menu::words(rest.strip_suffix(':').unwrap_or(rest));
        let first = words.first().map_or("", String::as_str);
        if ["expression", "text", "screen", "layer"].contains(&first) {
            self.comment_out(indent, line, &format!("`{kw} {first}` is not converted"));
            return false;
        }
        let stops = ["at", "with", "behind", "onlayer", "zorder", "as"];
        let stop = |from: usize| {
            (from..words.len()).find(|k| stops.contains(&words[*k].as_str())).unwrap_or(words.len())
        };
        // `show eileen -blush` takes a look off here too; `scene` and `hide` have none to take.
        let mut image = words[..stop(0)].to_vec();
        image.retain(|w| kw == "show" || !w.starts_with('-'));
        if let Some(bad) = image.iter().find(|w| !is_ident(w.strip_prefix('-').unwrap_or(w))) {
            self.comment_out(indent, line, &format!("image word `{bad}` is not a Kulisa name"));
            return false;
        }
        if image.is_empty() && kw != "scene" {
            self.comment_out(indent, line, "not converted");
            return false;
        }
        let (mut at, mut with, mut own_tag) = (Vec::new(), None, None);
        let mut k = stop(0);
        while k < words.len() {
            let end = stop(k + 1);
            let value = words[k + 1..end].join(" ");
            match words[k].as_str() {
                "at" => at = expr::tokenize(&value).unwrap_or_default(),
                "with" => with = self.with(&value, line.no),
                "as" if is_ident(&value) && kw != "hide" => own_tag = Some(value),
                other => self.tally(line.no, format!("`{other} {value}` was dropped")),
            }
            k = end;
        }
        // At the end of a line, or a line of its own.
        let after = |with: &Option<String>| match with {
            Some(w) if w.starts_with("with ") => format!(" {w}"),
            _ => String::new(),
        };
        match kw {
            "scene" => {
                self.moved.clear();
                self.on_top.clear();
            }
            "hide" => {
                self.moved.remove(&image[0]);
                self.on_top.remove(&image[0]);
            }
            _ => {}
        }
        if kw == "hide" || image.is_empty() {
            let tag = image.first().map(|t| format!(" {t}")).unwrap_or_default();
            self.push(indent, format!("{kw}{tag}{}", after(&with)));
            return true;
        }

        // A block can change the picture as well.
        let pictures = atl::pictures(&self.scope, block);
        let picture = if pictures.again { pictures.list.first() } else { pictures.list.last() };
        if let Some((picture, _)) = picture {
            let named: Vec<String> = picture.image.split_whitespace().map(str::to_string).collect();
            if named.first() == image.first() && named.iter().all(|w| is_ident(w)) {
                if pictures.list.len() > 1 || !pictures.at_once {
                    self.tally(
                        line.no,
                        "a block that changes the picture on the way shows one from the start",
                    );
                } else if let (None, Some(w)) = (&with, &picture.with) {
                    with = self.with(w, line.no);
                }
                image = named;
            } else {
                self.tally(line.no, "a picture in the block of a `show` was left out");
            }
        }

        let mut name = image.join(" ");
        let mut own = self.moving_images.get(&name).cloned();
        let bare = image.len() == 1 && own.is_none();
        // Under another tag, the picture needs a name that starts with it.
        if let Some(tag) = own_tag.filter(|tag| *tag != image[0]) {
            image.insert(0, tag);
            let of = std::mem::replace(&mut name, image.join(" ")).to_lowercase();
            if !self.aliases.iter().any(|(n, ..)| *n == name) {
                self.aliases.push((name.clone(), of, self.file.clone(), line.no));
            }
        }
        let tag = image[0].clone();
        // Its own movement can be going on already.
        if matches!(self.on_top.get(&tag), Some((_, Some(of))) if *of == name) {
            own = None;
        }
        // What the image before did ends with it.
        let was = if bare { None } else { self.moved.remove(&tag) };
        let same = was.as_ref().is_none_or(|(was, _)| *was == name);
        let reset = was.map(|(_, changed)| [atl::reset(&changed)]);

        let mut sources: Vec<Source> = own.as_deref().map(Source::Block).into_iter().collect();
        let of_image = sources.len();
        sources.extend(atl::arguments(&at).into_iter().map(Source::At));
        if !block.is_empty() {
            sources.push(Source::Block(block));
        }
        let moved = sources.len() > of_image;
        let mut steps = atl::steps(&self.scope, &sources);
        // Now on top of the others, its movement is done with being one of them.
        if let Some(reset) = reset.as_ref().filter(|_| !same || !steps.beside.is_empty()) {
            sources.insert(0, Source::Block(reset));
            steps = atl::steps(&self.scope, &sources);
            sources.remove(0);
        }
        let mut own_loop = false;
        if let Some(own) = &own {
            // What the image itself lost is said where it is defined.
            let mut own = atl::steps(&self.scope, &[Source::Block(own)]);
            own_loop = own.lines.last().is_some_and(|l| l == "repeat") && !steps.beside.is_empty();
            steps.notes.retain(|n| n == atl::TURNS || !own.notes.contains(n));
            steps.left_out.retain(|l| !own.left_out.contains(l));
            if moved {
                let others = atl::steps(&self.scope, &sources[of_image..]).changes;
                own.changes.retain(|k| !others.contains(k));
            }
            if !own.changes.is_empty() && !own_loop {
                self.moved.insert(tag.clone(), (name.clone(), own.changes));
            }
        }
        for n in &steps.notes {
            self.tally(line.no, n.clone());
        }
        self.inlined.append(&mut steps.inlined);
        self.used_transforms.append(&mut steps.uses);

        // A loop that plays on top of them, until something else moves the picture.
        let on_top = self.on_top.get(&tag).cloned();
        let ends = match &on_top {
            Some((_, None)) => moved,
            Some((_, Some(of))) => *of != name && !bare,
            None => false,
        };
        let animate = if !steps.beside.is_empty() {
            let plays =
                self.loop_named(if own_loop { &name } else { &tag }, std::mem::take(&mut steps.beside));
            self.on_top.insert(tag.clone(), (plays.clone(), own_loop.then(|| name.clone())));
            on_top.is_none_or(|(before, _)| before != plays).then(|| format!("animate {tag} {plays}"))
        } else if ends {
            self.on_top.remove(&tag);
            Some(format!("animate {tag}"))
        } else {
            None
        };

        let at = steps.at.as_ref().map(|p| format!(" at {p}")).unwrap_or_default();
        let colon = |steps: &[String]| if steps.is_empty() { "" } else { ":" };
        let mut on_its_own = with.clone().filter(|w| !w.starts_with("with ") || animate.is_some());
        if steps.before.is_empty() {
            let with = with.filter(|_| on_its_own.is_none());
            self.push(indent, format!("{kw} {name}{at}{}{}", after(&with), colon(&steps.lines)));
        } else {
            // A movement that repeats after another one is a `show` of its own.
            self.push(indent, format!("{kw} {name}{at}:"));
            for l in &steps.before {
                self.push(indent + 4, l);
            }
            self.push(indent, format!("show {tag}:"));
            on_its_own = with;
        }
        for l in &steps.lines {
            self.push(indent + 4, l);
        }
        for l in &steps.left_out {
            self.push(indent, format!("# Ren'Py: {}", l.replace('\n', " ")));
        }
        if let Some(animate) = animate {
            self.push(indent, animate);
        }
        if let Some(with) = on_its_own {
            self.push(indent, with);
        }
        true
    }

    /// The name of a transform with these steps, for `animate`.
    fn loop_named(&mut self, of: &str, steps: Vec<String>) -> String {
        if let Some((name, _)) = self.loops.iter().find(|(_, s)| **s == steps) {
            return name.clone();
        }
        let mut name = format!("{}_loop", of.replace(' ', "_"));
        while self.loops.contains_key(&name) || self.scope.transforms.contains_key(&name) {
            name.push('_');
        }
        self.loops.insert(name.clone(), steps);
        name
    }

    /// The game's `transform`s that the stories name, as a story file of their own.
    fn movement_file(&mut self) -> Option<String> {
        let mut found: BTreeMap<String, Steps> = BTreeMap::new();
        let mut wanted: Vec<String> = std::mem::take(&mut self.used_transforms).into_iter().collect();
        while let Some(name) = wanted.pop() {
            if let Some(steps) = atl::transform(&self.scope, &name).filter(|_| !found.contains_key(&name)) {
                wanted.extend(steps.uses.iter().cloned());
                self.inlined.extend(steps.inlined.iter().cloned());
                found.insert(name, steps);
            }
        }
        let mut out =
            String::from("# Places and movements of the Ren'Py game, for `show x at NAME` and steps.\n");
        for (name, steps) in &found {
            let t = &self.scope.transforms[name];
            let (line, file) = (t.line, t.file.clone());
            self.file = file;
            for n in &steps.notes {
                self.note(line, format!("transform `{name}`: {n}"));
            }
            out.push_str(&format!("\ntransform {name}:\n"));
            for l in &steps.lines {
                out.push_str(&format!("    {l}\n"));
            }
        }
        for (name, steps) in &self.loops {
            out.push_str(&format!("\ntransform {name}:\n"));
            for l in steps {
                out.push_str(&format!("    {l}\n"));
            }
        }
        // Screens can have the others.
        let mut others: BTreeMap<String, (usize, Vec<String>)> = BTreeMap::new();
        for (name, t) in &self.scope.transforms {
            if !found.contains_key(name) && !self.inlined.contains(name) {
                let of_file = others.entry(t.file.clone()).or_insert((t.line, Vec::new()));
                of_file.0 = of_file.0.min(t.line);
                of_file.1.push(format!("`{name}`"));
            }
        }
        for (file, (line, names)) in others {
            self.file = file;
            self.note(
                line,
                format!("transforms that no picture of the story uses were left out: {}", names.join(", ")),
            );
        }
        (!found.is_empty() || !self.loops.is_empty()).then_some(out)
    }

    /// What `game/config.luau` needs for the stories: the table, and the lines.
    fn config(&self) -> Vec<(&'static str, String)> {
        let field = |table: &str, name: &str| match is_ident(name) {
            true => format!("config.{table}.{name}"),
            false => format!("config.{table}[{name:?}]"),
        };
        let mut out = Vec::new();
        if self.info.size.is_some() {
            out.push(("background_positions", RENPY_PLACES.to_string()));
            out.push((
                "background_scale",
                "-- Pictures show in their own size, backgrounds as well.\nconfig.background_scale = 1"
                    .to_string(),
            ));
        }
        out.extend(
            self.solids
                .iter()
                .map(|(name, color)| ("solids", format!("{} = {color:?}", field("solids", name)))),
        );
        for (name, frames) in &self.frames {
            let mut items: Vec<String> = frames
                .list
                .iter()
                .map(|(name, time, fade)| {
                    let fade =
                        if *fade > 0.0 { format!(", fade = {}", atl::num(*fade)) } else { String::new() };
                    format!("{{ {name:?}, {}{fade} }}", atl::num(*time))
                })
                .collect();
            if !frames.again {
                items.push("loop = false".into());
            }
            out.push((
                "frames",
                format!("{} = {{\n    {},\n}}", field("frames", name), items.join(",\n    ")),
            ));
        }
        if !self.transitions.is_empty() {
            let list = self.transitions.iter().map(|(name, luau)| format!("    {name} = {luau},\n"));
            let list: String = list.collect();
            out.push((
                "transitions",
                format!(
                    "-- The transitions that the story names.\nfor name, transition in {{\n{list}}} do\n    config.transitions[name] = transition\nend"
                ),
            ));
        }
        out
    }

    /// The game path of an audio file named in a script: as written, under `audio/`, or a
    /// Ren'Py audio name (`define audio.x = "..."` or a file in `audio/`).
    fn audio_path(&mut self, name: &str, line: usize) -> Option<String> {
        // `<from 1 to 2.0>file.ogg` plays part of a file: the whole file plays here.
        if let Some(rest) = name.strip_prefix('<')
            && let Some((spec, file)) = rest.split_once('>')
        {
            self.tally(line, format!("partial playback `<{spec}>` was dropped (the whole file plays)"));
            return self.audio_path(file.trim(), line);
        }
        if let Some(file) = self.audio_names.get(name).cloned() {
            return self.audio_path(&file, line);
        }
        for candidate in [name.to_string(), format!("audio/{name}")] {
            if self.files.contains(&candidate) {
                self.audio.insert(candidate.clone());
                return Some(candidate);
            }
        }
        // Ren'Py names files in audio/ after their stem (`audio/sunflower.ogg` -> sunflower).
        let by_stem = self.files.iter().find(|f| {
            f.strip_prefix("audio/")
                .and_then(|p| p.rsplit_once('.'))
                .is_some_and(|(stem, _)| stem.to_lowercase().replace([' ', '-'], "_") == name)
        });
        if let Some(f) = by_stem.cloned() {
            self.audio.insert(f.clone());
            return Some(f);
        }
        self.tally(line, format!("audio file `{name}` was not found in the game"));
        None
    }

    fn audio_statement(&mut self, kw: &str, rest: &str, line: &Line, indent: usize) -> bool {
        let channel_of = |c: &str| if c == "audio" { "sound".to_string() } else { c.to_string() };
        if kw == "stop" {
            let mut words = rest.split_whitespace();
            let channel = channel_of(words.next().unwrap_or("music"));
            let fade = match (words.next(), words.next()) {
                (Some("fadeout"), Some(n)) => n.parse::<f32>().ok().map(|n| format!(" fadeout {n}")),
                _ => None,
            };
            self.push(indent, format!("stop {channel}{}", fade.unwrap_or_default()));
            return true;
        }
        let (channel, rest) = if kw == "voice" {
            if rest.trim() == "sustain" {
                return false;
            }
            ("voice".to_string(), rest)
        } else {
            let (c, r) = first_word(rest);
            (channel_of(c), r)
        };
        if kw == "queue" {
            self.note(line.no, "`queue` became `play`");
        }
        let chars: Vec<char> = rest.chars().collect();
        let (file, after) = match expr::string_at(&chars, 0) {
            Ok(Some((f, after))) => (f, chars[after..].iter().collect::<String>()),
            _ if rest.starts_with('[') => {
                let inner: Vec<char> = rest[1..].chars().collect();
                match expr::string_at(&inner, 0) {
                    Ok(Some((f, _))) => {
                        self.note(line.no, "a playlist became its first file");
                        (f, rest.split_once(']').map_or("", |(_, a)| a).to_string())
                    }
                    _ => {
                        self.comment_out(indent, line, "not converted");
                        return false;
                    }
                }
            }
            _ => {
                let (name, after) = first_word(rest);
                (name.to_string(), after.to_string())
            }
        };
        let Some(path) = self.audio_path(&file, line.no) else {
            self.push(indent, format!("# Ren'Py: {}", line.text));
            return false;
        };
        let ext = path.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase());
        if !["ogg", "opus", "mp3", "wav", "flac"].contains(&ext.as_str()) {
            self.tally(
                line.no,
                format!(
                    "`.{ext}` audio does not play in Kulisa (Ogg Vorbis and Opus, MP3, WAV and FLAC do); convert it, \
                     for example `ffmpeg -i music.{ext} -c:a libvorbis music.ogg`, and change the `play` lines"
                ),
            );
        }
        let mut s = format!("play {channel} {}", quote(&path));
        let mut words = after.split_whitespace();
        while let Some(w) = words.next() {
            match w {
                "fadein" => {
                    if let Some(n) = words.next().and_then(|n| n.parse::<f32>().ok()) {
                        s.push_str(&format!(" fadein {n}"));
                    }
                }
                "fadeout" | "volume" => {
                    words.next();
                }
                "loop" | "noloop" => s.push_str(&format!(" {w}")),
                _ => {}
            }
        }
        self.push(indent, s);
        true
    }

    /// `x = renpy.input("Prompt", default="Sam")`, or a bare `renpy.input(...)`: an `input`
    /// statement (after `$ x = "Sam"` for the default). None when it does not fit.
    fn input_call(&mut self, code: &str, line: &Line, indent: usize) -> Option<()> {
        use expr::Tok;
        let (var, call) = match code.split_once('=') {
            Some((l, r)) if is_ident(l.trim()) && r.trim_start().starts_with("renpy.input(") => {
                (Some(l.trim()), r.trim())
            }
            _ => (None, code.starts_with("renpy.input(").then_some(code)?),
        };
        if var.is_some_and(|v| v.starts_with('_')) {
            return None;
        }
        let toks = expr::tokenize(call.strip_prefix("renpy.input(")?.strip_suffix(')')?).ok()?;
        let parts = expr::split_commas(&toks);
        let prompt = match parts.first()? {
            [Tok::Str(s)] => s.clone(),
            [Tok::Ident(u), Tok::Open('('), Tok::Str(s), Tok::Close(')')] if u == "_" => s.clone(),
            _ => return None,
        };
        let mut default = None;
        let mut dropped = Vec::new();
        for part in &parts[1..] {
            match part {
                [Tok::Ident(k), Tok::Op(eq), rest @ ..] if eq == "=" && k == "default" => {
                    default = Some(expr::expr_toks(rest, &self.flags).ok()?);
                }
                [Tok::Ident(k), Tok::Op(eq), ..] if eq == "=" => dropped.push(format!("`{k}=`")),
                _ => return None,
            }
        }
        if !dropped.is_empty() {
            self.note(line.no, format!("`renpy.input` options {} were left out", dropped.join(", ")));
        }
        let (prompt, tag_notes) = text::say_text(&prompt);
        for n in tag_notes {
            self.note(line.no, n);
        }
        match (var, default) {
            (Some(v), Some(d)) => self.push(indent, format!("$ {v} = {d}")),
            (None, Some(_)) => {}
            // Ren'Py starts the field empty.
            (Some(v), None) => self.push(indent, format!("$ {v} = \"\"")),
            (None, None) => {}
        }
        let var = var.map(|v| format!("{v} ")).unwrap_or_default();
        self.push(indent, format!("input {var}{}", quote(&prompt)));
        Some(())
    }

    fn dollar(&mut self, code: &str, line: &Line, indent: usize) -> bool {
        if self.input_call(code, line, indent).is_some() {
            return true;
        }
        if let Some(args) = code.strip_prefix("renpy.pause(") {
            let secs = args.trim_end_matches(')').split(',').next().unwrap_or("").trim();
            match secs.parse::<f32>() {
                Ok(s) => self.push(indent, format!("pause {s}")),
                Err(_) => self.push(indent, "pause"),
            }
            return true;
        }
        if let Some(args) = code.strip_prefix("renpy.movie_cutscene(") {
            let name = args.trim_end_matches(')').split(',').next().unwrap_or("").trim();
            let name = name.trim_matches(|c| c == '"' || c == '\'');
            if !name.is_empty() && !name.contains(['[', '{']) {
                if self.files.contains(name) {
                    self.audio.insert(name.to_string());
                } else {
                    self.note(line.no, format!("the video `{name}` was not found in the game folder"));
                }
                self.push(indent, format!("movie \"{name}\""));
                if !name.to_ascii_lowercase().ends_with(".mp4") {
                    self.note(line.no, format!("`{name}` is not an MP4, which is the one format every system plays; convert it (`ffmpeg -i {name} out.mp4`) and change the `movie` line"));
                }
                return true;
            }
        }
        match expr::statement(code, &self.flags) {
            Ok(s) if s.is_empty() => false,
            Ok(s) => {
                self.push(indent, format!("$ {s}"));
                true
            }
            Err(e) => {
                self.comment_out(indent, line, &format!("`$` line not converted ({e})"));
                false
            }
        }
    }

    /// A `python:` block inside a label: a `lua:` block when every line converts.
    fn python_block(&mut self, lines: &[Line], i: usize, next: usize, indent: usize) -> bool {
        let base = lines.get(i + 1).map_or(0, |l| l.indent);
        let mut converted = Vec::new();
        for l in &lines[i + 1..next] {
            if l.is_comment() {
                continue;
            }
            if l.indent != base {
                converted.clear();
                break;
            }
            match expr::statement(&l.text, &self.flags) {
                Ok(s) if s.is_empty() => {}
                Ok(s) => converted.push(s),
                Err(_) => {
                    converted.clear();
                    break;
                }
            }
        }
        // A flat block (no `if`, `for` or `def` inside) is a run of `$` lines: what converts
        // runs, the rest stays as comments.
        let code: Vec<&Line> = lines[i + 1..next].iter().filter(|l| !l.is_comment()).collect();
        let flat = !code.is_empty() && code.iter().all(|l| l.indent == base && !l.text.ends_with(':'));
        if converted.is_empty() && flat {
            let mut any = false;
            for l in code {
                any |= self.dollar(&l.text, l, indent);
            }
            return any;
        }
        if converted.is_empty() {
            self.python_comment(lines, i, next, indent, "Python code is not converted");
            return false;
        }
        self.push(indent, "lua:");
        for s in converted {
            self.push(indent + 4, s);
        }
        true
    }

    /// A say line: `who [attributes] "text" [with t]`, `"Name" "text"` or `"text"`. The `caption` of
    /// a menu is one too.
    fn say(&mut self, line: &Line, indent: usize, caption: bool) -> bool {
        let chars: Vec<char> = line.text.chars().collect();
        // The words before the text.
        let mut i = 0;
        let mut words: Vec<String> = Vec::new();
        let mut speaker_name: Option<String> = None;
        let text = loop {
            while chars.get(i).is_some_and(|c| c.is_whitespace()) {
                i += 1;
            }
            match expr::string_at(&chars, i) {
                Ok(Some((s, after))) => {
                    i = after;
                    // `"Name" "text"`: a string speaker.
                    let mut j = after;
                    while chars.get(j).is_some_and(|c| c.is_whitespace()) {
                        j += 1;
                    }
                    if words.is_empty()
                        && speaker_name.is_none()
                        && let Ok(Some((t, after2))) = expr::string_at(&chars, j)
                    {
                        speaker_name = Some(s);
                        i = after2;
                        break t;
                    }
                    break s;
                }
                Ok(None) => {}
                Err(e) => {
                    self.comment_out(indent, line, &format!("not converted ({e})"));
                    return false;
                }
            }
            let start = i;
            while chars.get(i).is_some_and(|c| !c.is_whitespace() && *c != '"' && *c != '\'') {
                i += 1;
            }
            if i == start {
                self.comment_out(indent, line, "not converted");
                return false;
            }
            words.push(chars[start..i].iter().collect());
        };
        let after: String = chars[i..].iter().collect();
        let after = after.trim();
        let mut with = None;
        if let Some(t) = after.strip_prefix("with ").filter(|_| !caption) {
            // On a line of its own before it: the text shows while the transition plays.
            with = self.with(t.trim(), line.no);
        } else if !after.is_empty()
            && !after.starts_with('(')
            && !after.starts_with("id ")
            && after != "nointeract"
        {
            self.note(line.no, format!("`{after}` after the text was dropped"));
        }

        let (body, tag_notes) = text::say_text(&text);
        for n in tag_notes {
            self.note(line.no, n);
        }
        let mut looks = String::new();
        let who: Option<String> = match (speaker_name, words.first().map(String::as_str)) {
            (Some(name), _) => {
                let mut id: String = name
                    .to_lowercase()
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                    .collect();
                id = format!("speaker_{}", id.trim_matches('_'));
                self.speakers.entry(name).or_insert(id).clone().into()
            }
            (None, None) => None,
            (None, Some("narrator" | "centered" | "vcentered" | "nvl_narrator")) => None,
            (None, Some(w)) if self.nameless.contains(w) => None,
            (None, Some("extend")) => {
                self.note(line.no, "`extend` became a new line by the same speaker");
                self.last_speaker.clone()
            }
            (None, Some(w)) if is_ident(w) => {
                // Looks stay on the line (`mila happy -tears @ laugh "..."`), as in Ren'Py.
                let mut seen_at = false;
                looks = words[1..]
                    .iter()
                    .filter(|a| {
                        let ok = is_ident(a.trim_start_matches('-')) || (*a == "@" && !seen_at);
                        seen_at |= *a == "@";
                        ok
                    })
                    .map(|a| format!(" {a}"))
                    .collect();
                self.used_speakers.entry(w.to_string()).or_insert_with(|| (self.file.clone(), line.no));
                Some(w.to_string())
            }
            (None, Some(w)) => {
                self.comment_out(indent, line, &format!("speaker `{w}` is not converted"));
                return false;
            }
        };
        if words.first().is_none_or(|w| w != "extend") {
            self.last_speaker = who.clone();
        }
        if let Some(with) = with {
            self.push(indent, with);
        }
        match who {
            Some(w) => self.push(indent, format!("{w}{looks} {}", quote(&body))),
            None => self.push(indent, quote(&body)),
        }
        true
    }
}

/// Where Ren'Py's own places are, for characters and backgrounds.
const RENPY_PLACES: &str = "\
-- Where Ren'Py's own places are.
for name, place in {
    left = { align_x = 0, align_y = 1 },
    center = { align_x = 0.5, align_y = 1 },
    right = { align_x = 1, align_y = 1 },
    topleft = { align_x = 0, align_y = 0 },
    top = { align_x = 0.5, align_y = 0 },
    topright = { align_x = 1, align_y = 0 },
    truecenter = { align_x = 0.5, align_y = 0.5 },
    offscreenleft = { pos_x = 0, anchor_x = 1, align_y = 1 },
    offscreenright = { pos_x = 1, anchor_x = 0, align_y = 1 },
} do
    config.positions[name] = place
    config.background_positions[name] = place
end";

/// Names a converted `define` or `default` may use without the story defining them.
const LUAU_GLOBALS: &[&str] = &[
    "math",
    "string",
    "table",
    "os",
    "utf8",
    "bit32",
    "buffer",
    "coroutine",
    "tostring",
    "tonumber",
    "type",
    "typeof",
    "pairs",
    "ipairs",
    "select",
    "print",
    "error",
    "assert",
    "pcall",
    "Character",
    "kulisa",
    // The story's data kept across playthroughs: always there, unset fields are nil.
    "persistent",
    expr::IN_HELPER,
    expr::TRUE_HELPER,
];

/// The names `value` (Luau) reads a field of, indexes or calls: those fail at startup when
/// nothing defines them, where a plain unknown name is only nil.
fn names_dereferenced(value: &str) -> Vec<String> {
    // The Python tokenizer reads Luau once its two own operators are spelled out: `~=` and
    // `#` (length, which fails on nil like a field read).
    const LEN: &str = "__luau_len__";
    let value = value.replace("~=", "!=").replace('#', &format!(" {LEN} "));
    let Ok(toks) = expr::tokenize(&value) else { return Vec::new() };
    let mut out = Vec::new();
    for (k, t) in toks.iter().enumerate() {
        let expr::Tok::Ident(name) = t else { continue };
        if name == LEN {
            continue;
        }
        if k > 0 && toks[k - 1] == expr::Tok::Ident(LEN.into()) {
            out.push(name.clone());
            continue;
        }
        // `a.b` reads a field; `a .. b` joins strings.
        let dot = expr::Tok::Op(".".into());
        let after_dot = k > 0 && toks[k - 1] == dot && (k < 2 || toks[k - 2] != dot);
        let accessed = (toks.get(k + 1) == Some(&dot) && matches!(toks.get(k + 2), Some(expr::Tok::Ident(_))))
            || matches!(toks.get(k + 1), Some(expr::Tok::Open('[' | '(')))
            // A table key: `{ [WORK] = 1 }` fails when WORK is nil.
            || (k > 0
                && toks[k - 1] == expr::Tok::Open('[')
                && toks.get(k + 1) == Some(&expr::Tok::Close(']'))
                && matches!(toks.get(k + 2), Some(expr::Tok::Op(e)) if e == "="));
        if !after_dot && accessed && !["and", "or", "not"].contains(&name.as_str()) {
            out.push(name.clone());
        }
    }
    out
}

/// Comments out `jump`s and `call`s to labels no story file has: a label Ren'Py has inside an
/// `if` or a choice (Kulisa's labels are top level, so the import flattens it), or one the game
/// never defines.
fn drop_dead_jumps(stories: &mut [(String, String)], notes: &mut Vec<Note>) {
    let labels: BTreeSet<String> = stories
        .iter()
        .flat_map(|(_, s)| s.lines())
        .filter_map(|l| l.strip_prefix("label ")?.strip_suffix(':').map(str::to_string))
        .collect();
    for (path, src) in stories.iter_mut() {
        let mut out = Vec::new();
        for (n, l) in src.lines().enumerate() {
            let t = l.trim_start();
            let indent = &l[..l.len() - t.len()];
            let target = t.strip_prefix("jump ").or_else(|| t.strip_prefix("call ")).map(str::trim);
            match target {
                Some(name) if !labels.contains(name) => {
                    notes.push(Note {
                        file: path.clone(),
                        line: n + 1,
                        message: format!(
                            "`{t}`: no label `{name}` (Ren'Py's may sit inside an `if` or a choice, which Kulisa's labels cannot), so the line is left out"
                        ),
                    });
                    out.push(format!("{indent}# Ren'Py: {t}"));
                    out.push(format!("{indent}pass"));
                }
                _ => out.push(l.to_string()),
            }
        }
        *src = out.join(
            "
",
        ) + "
";
    }
}

/// Comments out `define`/`default` lines that read from names the import left out (a
/// `default calendar = Calendar()` that stayed a comment takes `default today = calendar.day`
/// with it), so the game still starts.
fn drop_unresolved(stories: &mut [(String, String)], notes: &mut Vec<Note>) {
    let binding = |l: &str| -> Option<(String, String)> {
        let rest = l.strip_prefix("define ").or_else(|| l.strip_prefix("default "))?;
        let (name, value) = rest.split_once('=')?;
        Some((name.trim().to_string(), value.trim().to_string()))
    };
    let mut known: BTreeSet<String> =
        stories.iter().flat_map(|(_, s)| s.lines().filter_map(|l| binding(l).map(|b| b.0))).collect();
    loop {
        let mut changed = false;
        for (path, src) in stories.iter_mut() {
            let mut lines: Vec<String> = src.lines().map(str::to_string).collect();
            for (n, l) in lines.iter_mut().enumerate() {
                let Some((name, value)) = binding(l) else { continue };
                let missing = names_dereferenced(&value)
                    .into_iter()
                    .find(|r| !known.contains(r) && !LUAU_GLOBALS.contains(&r.as_str()));
                if let Some(m) = missing {
                    notes.push(Note {
                        file: path.clone(),
                        line: n + 1,
                        message: format!(
                            "`{name}` uses `{m}`, which the import left out, so it is left out too"
                        ),
                    });
                    *l = format!("# Ren'Py: {l}");
                    known.remove(&name);
                    changed = true;
                }
            }
            if changed {
                let mut text = lines.join("\n");
                text.push('\n');
                *src = text;
            }
        }
        if !changed {
            break;
        }
    }

    // The same in the story: `$` lines and conditions that read a field of, index or call a
    // name nothing gives a value would stop the game when they run. Names `$` lines and
    // `lua:` blocks assign count as given.
    for (_, src) in stories.iter() {
        for l in src.lines() {
            let t = l.trim_start();
            let t = t.strip_prefix("$ ").unwrap_or(t);
            let end = t.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(t.len());
            let (name, rest) = t.split_at(end);
            let rest = rest.trim_start();
            let assigns = ["=", "+=", "-=", "*=", "/=", "%=", "..="]
                .iter()
                .any(|op| rest.starts_with(op) && !rest.starts_with("=="));
            if is_ident(name) && assigns && l.starts_with(' ') {
                known.insert(name.to_string());
            }
        }
    }
    let missing = |code: &str| {
        names_dereferenced(code)
            .into_iter()
            .find(|r| !known.contains(r) && !LUAU_GLOBALS.contains(&r.as_str()))
    };
    for (path, src) in stories.iter_mut() {
        let mut out = Vec::new();
        let mut changed = false;
        for (n, l) in src.lines().enumerate() {
            let indent = &l[..l.len() - l.trim_start().len()];
            let t = l.trim_start();
            let note = |m: &str, what: &str| Note {
                file: path.clone(),
                line: n + 1,
                message: format!("`{t}` uses `{m}`, which the import left out; {what}"),
            };
            if let Some(code) = t.strip_prefix("$ ")
                && let Some(m) = missing(code)
            {
                notes.push(note(&m, "the line is left out"));
                out.push(format!("{indent}# Ren'Py: {t}"));
                out.push(format!("{indent}pass"));
                changed = true;
                continue;
            }
            let cond =
                ["if ", "elif "].iter().find_map(|kw| Some((*kw, t.strip_prefix(kw)?.strip_suffix(':')?)));
            if let Some((kw, c)) = cond
                && let Some(m) = missing(c)
            {
                notes.push(note(&m, "the branch is skipped (`false`)"));
                out.push(format!("{indent}# Ren'Py: {t}"));
                out.push(format!("{indent}{kw}false:"));
                changed = true;
                continue;
            }
            out.push(l.to_string());
        }
        if changed {
            let mut text = out.join("\n");
            text.push('\n');
            *src = text;
        }
    }
}

/// `screen main_menu()` as the template's `ui/main_menu.luau`.
#[derive(Debug)]
pub struct MainMenu {
    pub luau: String,
    /// Files to copy: from the Ren'Py game, to a path in the new game.
    pub copies: Vec<(PathBuf, String)>,
    /// The screens that went into it.
    screens: BTreeSet<String>,
    notes: Vec<Note>,
}

impl Import {
    /// For a caller that writes the main menu: its screens are no longer noted as left out,
    /// and what the conversion changed is.
    pub fn use_main_menu(&mut self) {
        let Some(menu) = &mut self.main_menu else { return };
        self.notes.retain(|n| {
            !menu.screens.iter().any(|s| n.message.starts_with(&format!("screen `{s}` was left out")))
        });
        self.notes.append(&mut menu.notes);
        self.notes.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
    }
}

/// A converted project.
#[derive(Debug, Default)]
pub struct Import {
    /// Story files: path in the new game (`story/script.kulisa`) and source.
    pub stories: Vec<(String, String)>,
    /// Files to copy: from the Ren'Py game, to a path in the new game.
    pub copies: Vec<(PathBuf, String)>,
    pub info: GameInfo,
    pub notes: Vec<Note>,
    /// The image the main menu shows (`images/<name>.png`), from `gui.main_menu_background`.
    pub menu_background: Option<String>,
    /// The game's own main menu, when it is not Ren'Py's stock layout.
    pub main_menu: Option<MainMenu>,
    /// `config.looks` lines for game/config.luau (layered images' expressions and defaults).
    pub looks: Vec<String>,
    /// `config.side_images` lines for game/config.luau.
    pub side_images: Vec<String>,
    /// What else game/config.luau needs: a table of it, and lines that add to it.
    pub config: Vec<(&'static str, String)>,
    /// `theme.*` lines for game/theme.luau (the look of the text box, choices, quick menu).
    pub theme: Vec<String>,
}

fn walk(dir: &Path, base: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            // Translations, caches and saves are not the game's script.
            if dir == base && ["tl", "cache", "saves"].contains(&name.as_str()) {
                continue;
            }
            walk(&path, base, out);
        } else if let Ok(rel) = path.strip_prefix(base) {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// Luau functions for what Python does differently, by the name converted code calls them.
const HELPERS: &[(&str, &str)] = &[
    (
        expr::IN_HELPER,
        r#"    -- Python's `x in c`: an item of a list, a key of a dict, or part of a string.
    function renpy_in(x, c)
        if type(c) == "string" then
            return type(x) == "string" and string.find(c, x, 1, true) ~= nil
        end
        if type(c) ~= "table" then
            return false
        end
        if #c > 0 then
            return table.find(c, x) ~= nil
        end
        return c[x] ~= nil
    end
"#,
    ),
    (
        expr::TRUE_HELPER,
        r#"    -- Python's truth: 0, "" and empty lists are false too. Gives `x` back when it is true.
    function renpy_true(x)
        if x == 0 or x == "" or (type(x) == "table" and next(x) == nil) then
            return false
        end
        return x
    end
"#,
    ),
];

/// The helpers the stories call, as a story file of their own.
fn helpers_file(stories: &[(String, String)]) -> Option<String> {
    let used = |name: &str| stories.iter().any(|(_, s)| s.contains(&format!("{name}(")));
    let code: Vec<&str> = HELPERS.iter().filter(|(name, _)| used(name)).map(|(_, code)| *code).collect();
    (!code.is_empty()).then(|| {
        format!(
            "# What Python does differently, as the Ren'Py import converts it.\nlua:\n{}",
            code.join("\n")
        )
    })
}

const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp"];

/// The game file an image of a layered image is: a file, a file named by an `image`
/// statement, or one found under images/ by name.
fn layer_file(
    img: &layered::Img,
    taken: &BTreeMap<String, String>,
    statements: &[(String, String, String, usize)],
    files: &[String],
) -> Option<String> {
    let find = |p: &str| [p.to_string(), format!("images/{p}")].into_iter().find(|f| files.contains(f));
    match img {
        layered::Img::File(p) => find(p),
        layered::Img::Name(n) => {
            taken.get(n).cloned().or_else(|| statements.iter().find(|s| s.0 == *n).and_then(|s| find(&s.1)))
        }
    }
}

/// A layered image as the template's folders: images/<tag>/base.png, then `NN_<layer>/<look>.png`
/// in Ren'Py's stacking order. Returns the copies and the note that says what happened; the
/// image names it used go into `parts`.
fn lay_out(
    li: &layered::Layered,
    taken: &BTreeMap<String, String>,
    statements: &[(String, String, String, usize)],
    files: &[String],
    game: &Path,
    parts: &mut BTreeSet<String>,
    expressions: Option<&Vec<String>>,
) -> (Vec<(PathBuf, String)>, String, Option<String>) {
    let tag = &li.tag;
    let png = |f: &str| f.to_lowercase().ends_with(".png");
    if tag.contains(' ') || !is_ident(tag) {
        return (
            Vec::new(),
            format!("layeredimage `{tag}` was left out: the template's layered images are named by one word"),
            None,
        );
    }
    let base = li.layers.first().filter(|l| l.fixed).and_then(|l| {
        let (_, img, _) = &l.looks[0];
        layer_file(img, taken, statements, files).filter(|f| png(f)).map(|f| (img, f))
    });
    let Some((base_img, base)) = base else {
        return (
            Vec::new(),
            format!(
                "layeredimage `{tag}` was left out: it starts with no `always` png to be its base (images/{tag}/base.png)"
            ),
            None,
        );
    };
    let mut copies = vec![(game.join(&base), format!("images/{tag}/base.png"))];
    if let layered::Img::Name(n) = base_img {
        parts.insert(n.clone());
    }
    let (mut layers, mut looks_count, mut missing) = (0, 0, Vec::new());
    let mut blinks = Vec::new();
    // Layers that show nothing until a look is asked for (a face, often).
    let mut no_default = Vec::new();
    for (n, layer) in li.layers.iter().skip(1).enumerate() {
        let folder = format!("{:02}_{}", n + 1, layer.name);
        let mut looks = layer.looks.clone();
        if let Some((pattern, prefix)) = &layer.auto {
            for name in taken.keys().filter(|k| k.starts_with(pattern.as_str())) {
                let look = format!("{prefix}{}", &name[pattern.len()..]);
                if name.len() > pattern.len() && !looks.iter().any(|l| l.0 == look) {
                    looks.push((look, layered::Img::Name(name.clone()), false));
                }
            }
            // Looks the `attribute_function` list names with this prefix, for images made in
            // Python (`renpy.image(...)` in a loop) that the import cannot list.
            let words = expressions.into_iter().flatten().flat_map(|e| e.split_whitespace());
            for look in words.filter(|w| !prefix.is_empty() && w.starts_with(prefix.as_str())) {
                if look.len() > prefix.len() && !looks.iter().any(|l| l.0 == look) {
                    let name = format!("{pattern}{}", &look[prefix.len()..]);
                    looks.push((look.to_string(), layered::Img::Name(name), false));
                }
            }
        }
        let before = copies.len();
        for (look, mut img, default) in looks {
            let mut file = layer_file(&img, taken, statements, files);
            // A blinking image made in Python (`DynamicBlink`, an ATL loop) has no file: its
            // open-eyed one stands in, so the face is not left without eyes.
            if file.is_none()
                && let layered::Img::Name(n) = &img
                && let Some(stem) = n.strip_suffix("_blink")
            {
                let open = layered::Img::Name(format!("{stem}_open"));
                if let Some(f) = layer_file(&open, taken, statements, files) {
                    blinks.push(format!("`{look}`"));
                    file = Some(f);
                    img = open;
                }
            }
            match file {
                Some(f) if png(&f) => {
                    if look != "default" {
                        copies.push((game.join(&f), format!("images/{tag}/{folder}/{look}.png")));
                        looks_count += 1;
                    }
                    if default {
                        copies.push((game.join(&f), format!("images/{tag}/{folder}/default.png")));
                    }
                    if let layered::Img::Name(n) = img {
                        parts.insert(n);
                    }
                }
                Some(f) => missing.push(format!("`{look}` (`{f}` is not a png)")),
                None => missing.push(format!("`{look}`")),
            }
        }
        if copies.len() > before {
            layers += 1;
            if !copies[before..].iter().any(|(_, to)| to.ends_with("/default.png")) {
                no_default.push(layer.name.clone());
            }
        }
    }
    let mut note = format!(
        "layeredimage `{tag}` became images/{tag}/: a base, {layers} layers and {looks_count} looks, named by Ren'Py's attributes (`show {tag} <attribute>`)"
    );
    if !no_default.is_empty() {
        note.push_str(&format!(
            "; layers without a default ({}) show nothing on `show {tag}` alone until `config.looks` in game/config.luau gives it a default look",
            no_default.join(", ")
        ));
    }
    if !li.bare.is_empty() {
        note.push_str(&format!(
            "; attributes without an image ({}) can stand for other looks with `config.looks` in game/config.luau",
            li.bare.join(", ")
        ));
    }
    if !li.left_out.is_empty() {
        let left: Vec<&str> = li.left_out.iter().map(String::as_str).collect();
        note.push_str(&format!("; left out: {}", left.join(", ")));
    }
    if !missing.is_empty() {
        note.push_str(&format!("; images not found: {}", missing.join(", ")));
    }
    if !blinks.is_empty() {
        note.push_str(&format!(
            "; blinking looks ({}) show their open-eyed image (the blink is made in Python)",
            blinks.join(", ")
        ));
    }
    let looks = looks_line(li, &copies, expressions, &mut note);
    (copies, note, looks)
}

/// The `config.looks` line of a layered image: its `attribute_function`'s list
/// (`"laugh eyes_laugh mouth_laugh"`, a `null` attribute and the looks it stands for) and its
/// `null` default. Words no layer has are named in `note`.
fn looks_line(
    li: &layered::Layered,
    copies: &[(PathBuf, String)],
    expressions: Option<&Vec<String>>,
    note: &mut String,
) -> Option<String> {
    let tag = &li.tag;
    let have: BTreeSet<&str> = copies
        .iter()
        .filter_map(|(_, to)| to.strip_prefix(&format!("images/{tag}/"))?.split_once('/'))
        .filter_map(|(_, file)| file.strip_suffix(".png"))
        .collect();
    let mut entries = Vec::new();
    let mut unknown = BTreeSet::new();
    for e in expressions.into_iter().flatten() {
        let mut words = e.split_whitespace();
        let Some(name) = words.next().filter(|w| li.bare.iter().any(|b| b == w)) else { continue };
        let looks: Vec<&str> = words.collect();
        for w in &looks {
            if !have.contains(w) {
                unknown.insert(w.to_string());
            }
        }
        entries.push((name.to_string(), looks.join(" ")));
    }
    if let Some(d) = &li.bare_default {
        entries.insert(0, ("default".into(), d.clone()));
    }
    if entries.is_empty() {
        return None;
    }
    if expressions.is_some() {
        note.push_str(&format!(
            "; its `attribute_function` list became `config.looks.{tag}` in game/config.luau (Python code itself is not run)"
        ));
    }
    if !unknown.is_empty() {
        let list: Vec<String> = unknown.iter().map(|w| format!("`{w}`")).collect();
        note.push_str(&format!(
            "; looks with no image show nothing until images/{tag}/<layer>/<look>.png exists: {}",
            list.join(", ")
        ));
    }
    let fields: Vec<String> = entries
        .iter()
        .map(|(k, v)| if is_ident(k) { format!("{k} = {v:?}") } else { format!("[{k:?}] = {v:?}") })
        .collect();
    Some(format!("config.looks.{tag} = {{ {} }}", fields.join(", ")))
}

/// Reads a Ren'Py project (the folder with `game/`, or `game/` itself).
pub fn import(project: &Path) -> Result<Import, String> {
    let game = if project.join("game").is_dir() { project.join("game") } else { project.to_path_buf() };
    let mut files = Vec::new();
    walk(&game, &game, &mut files);
    files.sort();
    let scripts: Vec<&String> = files.iter().filter(|f| f.ends_with(".rpy")).collect();
    if scripts.is_empty() {
        return Err(format!("{} has no .rpy scripts", game.display()));
    }
    let mut conv = Converter::new(files.iter().cloned().collect());
    conv.scope.game = game.clone();
    let mut sources = Vec::new();
    for f in &scripts {
        let src = std::fs::read_to_string(game.join(f)).map_err(|e| format!("{f}: {e}"))?;
        conv.file = f.to_string();
        conv.prescan(&src);
        sources.push((f.to_string(), src));
    }
    let mut out = Import::default();
    for (f, src) in &sources {
        let kulisa = conv.convert(f, src);
        // Ren'Py's generated gui, screens and options files hold nothing for the story.
        let has_story = kulisa.lines().any(|l| {
            let t = l.trim_start();
            !t.is_empty() && !t.starts_with('#')
        });
        if has_story {
            let name = f.trim_end_matches(".rpy");
            out.stories.push((format!("story/{name}.kulisa"), kulisa));
        }
    }
    if let Some(s) = conv.speakers_file() {
        out.stories.push(("story/speakers.kulisa".into(), s));
    }
    if let Some(movement) = conv.movement_file() {
        let path = "story/movement.kulisa";
        match out.stories.iter_mut().find(|(p, _)| p == path) {
            Some((_, story)) => story.push_str(&format!("\n{movement}")),
            None => out.stories.push((path.into(), movement)),
        }
    }
    if let Some(s) = helpers_file(&out.stories) {
        out.stories.push(("story/renpy.kulisa".into(), s));
    }
    drop_unresolved(&mut out.stories, &mut conv.notes);
    drop_dead_jumps(&mut out.stories, &mut conv.notes);

    // Images: every file under images/ is named after its file name (folders ignored,
    // lowercase), as Ren'Py does; `image` statements name the others.
    let mut taken = BTreeMap::new();
    for f in files.iter().filter(|f| f.starts_with("images/")) {
        let file_name = f.rsplit('/').next().unwrap_or(f);
        let Some((stem, ext)) = file_name.rsplit_once('.') else { continue };
        let ext = ext.to_lowercase();
        if !IMAGE_EXTENSIONS.contains(&ext.as_str()) {
            continue;
        }
        let name = stem.to_lowercase();
        if let Some(first) = taken.insert(name.clone(), f.clone()) {
            conv.file = f.clone();
            conv.note(
                0,
                format!("image `{name}` is defined by both {first} and {f}; the second was skipped"),
            );
            taken.insert(name, first);
            continue;
        }
        out.copies.push((game.join(f), format!("images/{name}.{ext}")));
    }
    for (name, path, file, line) in conv.images.clone() {
        let src = [path.clone(), format!("images/{path}")].into_iter().find(|p| files.contains(p));
        conv.file = file;
        match src {
            Some(src) => {
                let ext = src.rsplit_once('.').map_or("png", |(_, e)| e).to_lowercase();
                if IMAGE_EXTENSIONS.contains(&ext.as_str()) {
                    out.copies.push((game.join(&src), format!("images/{name}.{ext}")));
                } else {
                    conv.note(line, format!("image `{name}`: `.{ext}` images are not supported"));
                }
            }
            None => conv.note(line, format!("image `{name}`: `{path}` was not found")),
        }
    }
    // Images that show another one: a copy of it under their own name.
    let alias_of: BTreeMap<String, String> =
        conv.aliases.iter().map(|(name, of, ..)| (name.to_lowercase(), of.clone())).collect();
    let named: BTreeMap<String, String> = taken
        .iter()
        .map(|(n, f)| (n.clone(), f.clone()))
        .chain(conv.images.iter().map(|(n, p, _, _)| (n.to_lowercase(), p.clone())))
        .collect();
    for (name, mut of, file, line) in conv.aliases.clone() {
        for _ in 0..8 {
            of = alias_of.get(&of).cloned().unwrap_or(of);
        }
        // Ren'Py has this one from the start.
        let black = (of == "black" && !named.contains_key(&of)).then(|| "#000".to_string());
        let color =
            conv.solids.iter().find(|(n, _)| n.to_lowercase() == of).map(|(_, c)| c.clone()).or(black);
        let frames = conv.frames.iter().find(|(n, _)| n.to_lowercase() == of).map(|(_, f)| f.clone());
        if color.is_some() || frames.is_some() {
            conv.solids.extend(color.map(|c| (name.clone(), c)));
            conv.frames.extend(frames.map(|f| (name, f)));
            continue;
        }
        let src = named
            .get(&of)
            .and_then(|p| [p.clone(), format!("images/{p}")].into_iter().find(|p| files.contains(p)));
        conv.file = file;
        match src {
            Some(src) => {
                let ext = src.rsplit_once('.').map_or("png", |(_, e)| e).to_lowercase();
                out.copies.push((game.join(&src), format!("images/{name}.{ext}")));
            }
            None => conv.note(line, format!("image `{name}`: the image `{of}` was not found")),
        }
    }
    // The images that transitions follow.
    for (mask, (file, line)) in std::mem::take(&mut conv.masks) {
        let to = transitions::mask_path(&mask);
        match [mask.clone(), format!("images/{mask}")].into_iter().find(|p| files.contains(p)) {
            Some(src) => out.copies.push((game.join(src), to)),
            None => {
                conv.file = file;
                conv.note(
                    line,
                    format!("the image `{mask}` of a transition was not found; it plays as a dissolve"),
                );
                for t in conv.transitions.values_mut().filter(|t| t.contains(&quote(&to))) {
                    *t = "config.transitions.dissolve".into();
                }
            }
        }
    }
    // Images that show others one after another do without the ones that are not there.
    let have: BTreeSet<String> = out
        .copies
        .iter()
        .filter_map(|(_, to)| Some(to.strip_prefix("images/")?.rsplit_once('.')?.0.to_string()))
        .collect();
    for (name, mut frames) in std::mem::take(&mut conv.frames) {
        // With a color among them, what they end with stays: the template plays only images.
        if frames.list.iter().any(|(image, ..)| conv.solids.contains_key(image)) {
            let last = frames.list.split_off(frames.list.len() - 1);
            conv.file = frames.file.clone();
            conv.note(
                frames.line,
                format!("image `{name}` shows only its last picture, as colors cannot play among images"),
            );
            let mut colors = frames
                .list
                .iter()
                .chain(&last)
                .filter_map(|(image, ..)| conv.solids.remove(image).filter(|_| *image == last[0].0));
            if let Some(color) = colors.by_ref().last() {
                conv.solids.insert(name, color);
                continue;
            }
            frames.list = last;
        }
        let (found, missing) = frames.list.into_iter().partition(|(image, ..)| have.contains(image));
        frames.list = found;
        for (image, ..) in &missing as &Vec<(String, f64, f64)> {
            // One of its own can have said so.
            let said = format!("image `{image}`: ");
            if !conv.notes.iter().any(|n| n.message.starts_with(&said)) {
                conv.file = frames.file.clone();
                conv.note(frames.line, format!("image `{name}`: the image `{image}` was not found"));
            }
        }
        if !frames.list.is_empty() {
            conv.frames.insert(name, frames);
        }
    }
    // Layered images become layer folders; their parts need no copy of their own unless a
    // story shows them by name.
    let statements = conv.images.clone();
    let mut parts = BTreeSet::new();
    for li in std::mem::take(&mut conv.layered) {
        conv.file = li.file.clone();
        let expressions = li.function_arg.as_ref().and_then(|a| conv.string_lists.get(a)).cloned();
        let (copies, note, looks) =
            lay_out(&li, &taken, &statements, &files, &game, &mut parts, expressions.as_ref());
        out.copies.extend(copies);
        out.looks.extend(looks);
        conv.note(li.line, note);
    }
    out.side_images = conv.side_images.iter().map(|t| format!("config.side_images.{t} = true")).collect();
    out.config = conv.config();
    let shown_by_name = |name: &str| {
        out.stories.iter().any(|(_, s)| s.contains(name)) || out.config.iter().any(|(_, s)| s.contains(name))
    };
    let unused: BTreeSet<String> = parts
        .iter()
        .filter(|n| !shown_by_name(n))
        .filter_map(|n| {
            taken
                .get(n)
                .map(|f| format!("images/{n}.{}", f.rsplit('.').next().unwrap_or("png").to_lowercase()))
        })
        .collect();
    out.copies.retain(|(_, to)| !unused.contains(to));
    // The main menu's background (Ren'Py's gui/main_menu.png) is an image of the game (a
    // color is skipped).
    if let Some(bg) = conv.info.menu_background.clone().filter(|b| !b.starts_with('#')) {
        let ext = bg.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_lowercase());
        conv.file = "gui.rpy".into();
        if !files.contains(&bg) {
            conv.note(0, format!("the main menu background `{bg}` was not found"));
        } else if IMAGE_EXTENSIONS.contains(&ext.as_str()) {
            out.copies.push((game.join(&bg), format!("images/main menu.{ext}")));
            out.menu_background = Some("main menu".into());
        } else {
            conv.note(0, format!("the main menu background `{bg}` is not an image file"));
        }
    }
    // The window icon becomes the app icon (Ren'Py projects start with gui/window_icon.png).
    match &conv.info.icon {
        Some(icon) if files.contains(icon) => out.copies.push((game.join(icon), "icon.png".into())),
        Some(icon) => {
            conv.file = "options.rpy".into();
            conv.note(0, format!("the window icon `{icon}` was not found"));
        }
        None => {}
    }
    for a in &conv.audio {
        out.copies.push((game.join(a), a.clone()));
    }
    let theme = look::theme(&sources, &conv.files);
    out.theme = theme.lines;
    for (from, to) in theme.files {
        out.copies.push((game.join(from), to));
    }
    conv.notes.extend(theme.notes);
    let menu = menu::convert(&sources, &conv.files, conv.info.size.unwrap_or((1920, 1080)));
    match menu.menu {
        // What it says holds once someone writes the menu: see `Import::use_main_menu`.
        Some(m) => {
            let copies = m.files.into_iter().map(|(from, to)| (game.join(from), to)).collect();
            let (screens, notes) = (menu.screens, menu.notes);
            out.main_menu = Some(MainMenu { luau: m.luau, copies, screens, notes });
        }
        // Why the template's menu stays.
        None => conv.notes.extend(menu.notes),
    }
    out.info = conv.info.clone();
    out.notes = std::mem::take(&mut conv.notes);
    out.notes.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
    Ok(out)
}

#[cfg(test)]
mod tests;
