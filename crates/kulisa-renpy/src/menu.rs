//! A game's own main menu: `screen main_menu()` and the screens it `use`s, as the
//! template's `ui/main_menu.luau`, built with the public UI API and calling the template's
//! actions. Boxes, frames, images, text and buttons convert, with the literal values their
//! styles give them (`gui.*` defines included); the rest is noted.
//!
//! A menu that is Ren'Py's stock layout (a plain column of text buttons on the left) is left
//! alone: the template's menu already looks like it.

use std::collections::{BTreeMap, BTreeSet};

use crate::expr::{Tok, quote, split_commas, tokenize};
use crate::{Line, Note, block_end, logical_lines};

/// The converted menu and what it uses.
pub(crate) struct Converted {
    pub luau: String,
    /// Files to copy: (path in the Ren'Py game folder, path in the new game).
    pub files: Vec<(String, String)>,
}

pub(crate) struct Outcome {
    pub menu: Option<Converted>,
    /// The screens that went into the menu.
    pub screens: BTreeSet<String>,
    pub notes: Vec<Note>,
}

/// Where the menu's files go in the new game, apart from the template's own.
const FOLDER: &str = "menu";

// The game's definitions ------------------------------------------------------------------

pub(crate) struct Screen {
    pub(crate) file: String,
    pub(crate) line: usize,
    pub(crate) body: Vec<Line>,
}

#[derive(Default)]
struct StyleDef {
    parent: Option<String>,
    /// (property, value as written).
    props: Vec<(String, String)>,
}

#[derive(Default)]
pub(crate) struct Defs {
    pub(crate) screens: BTreeMap<String, Screen>,
    styles: BTreeMap<String, StyleDef>,
    defines: BTreeMap<String, String>,
    /// Image names (Ren'Py's) to files of the game.
    images: BTreeMap<String, String>,
    pub(crate) files: BTreeSet<String>,
}

impl Defs {
    pub(crate) fn read(sources: &[(String, String)], files: &BTreeSet<String>) -> Self {
        let mut defs = Defs { files: files.clone(), ..Default::default() };
        for f in files.iter().filter(|f| f.starts_with("images/")) {
            if let Some((stem, _)) = f.rsplit('/').next().and_then(|n| n.rsplit_once('.')) {
                defs.images.entry(stem.to_lowercase()).or_insert_with(|| f.clone());
            }
        }
        for (file, src) in sources {
            let lines: Vec<Line> = logical_lines(src).into_iter().filter(|l| !l.is_comment()).collect();
            defs.block(file, &lines, 0, lines.len());
        }
        defs
    }

    fn block(&mut self, file: &str, lines: &[Line], start: usize, end: usize) {
        let mut i = start;
        while i < end {
            let next = block_end(lines, i, end);
            let (head, opens) = opens_block(&lines[i].text);
            let words = words(head);
            let body = &lines[i + 1..next];
            match words.first().map(String::as_str) {
                Some("screen") => {
                    let name = words.get(1).map_or("", |w| w.split('(').next().unwrap_or(""));
                    // `variant "touch"` screens are for other devices.
                    let at = body.first().map_or(0, |l| l.indent);
                    if !body.iter().any(|l| l.indent == at && l.text.starts_with("variant ")) {
                        let screen =
                            Screen { file: file.to_string(), line: lines[i].no, body: body.to_vec() };
                        self.screens.insert(name.to_string(), screen);
                    }
                }
                Some("style") => self.style_statement(&words, body),
                Some("init") if opens && !head.contains("python") => self.block(file, lines, i + 1, next),
                Some("define") => {
                    let rest = head["define".len()..].trim_start();
                    let rest = rest.trim_start_matches(|c: char| c == '-' || c.is_ascii_digit()).trim();
                    if let Some((name, value)) = rest.split_once('=') {
                        self.defines.insert(name.trim().to_string(), value.trim().to_string());
                    }
                }
                Some("image") => {
                    if let Some((name, value)) = head["image".len()..].split_once('=')
                        && let Some(Value::Str(path)) = self.eval(value.trim())
                    {
                        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
                        self.images.insert(name, path);
                    }
                }
                _ => {}
            }
            i = next;
        }
    }

    /// `style name [is parent] [property value ...][:]` and its block.
    fn style_statement(&mut self, header: &[String], body: &[Line]) {
        let Some(name) = header.get(1) else { return };
        let mut parent = None;
        let mut props = Vec::new();
        let mut clear = false;
        let mut lines: Vec<Vec<String>> = vec![header[2..].to_vec()];
        lines.extend(body.iter().map(|l| words(&l.text)));
        for line in lines {
            let mut w = line.into_iter();
            while let Some(key) = w.next() {
                match key.as_str() {
                    "clear" => clear = true,
                    "is" => parent = w.next(),
                    // Another device's look.
                    "variant" => return,
                    _ => {
                        if let Some(value) = w.next() {
                            props.push((key, value));
                        }
                    }
                }
            }
        }
        let def = self.styles.entry(name.clone()).or_default();
        if clear {
            def.props.clear();
        }
        if parent.is_some() {
            def.parent = parent;
        }
        def.props.extend(props);
    }

    pub(crate) fn eval(&self, src: &str) -> Option<Value> {
        self.eval_at(&tokenize(src).ok()?, 0)
    }

    fn eval_at(&self, toks: &[Tok], depth: usize) -> Option<Value> {
        if depth > 8 {
            return None;
        }
        let number = |n: &str| {
            if n.contains('.') { n.parse().ok().map(Value::Float) } else { n.parse().ok().map(Value::Int) }
        };
        match toks {
            [Tok::Str(s)] => return Some(Value::Str(s.clone())),
            [Tok::Num(n)] => return number(n),
            [Tok::Op(o), Tok::Num(n)] if o.starts_with('-') => {
                return match number(n)? {
                    Value::Int(v) => Some(Value::Int(-v)),
                    Value::Float(v) => Some(Value::Float(-v)),
                    _ => None,
                };
            }
            [Tok::Open('('), inner @ .., Tok::Close(')')] => {
                let parts = split_commas(inner);
                if parts.len() == 1 && inner.last() != Some(&Tok::Comma) {
                    return self.eval_at(parts[0], depth + 1);
                }
                return parts
                    .iter()
                    .map(|p| self.eval_at(p, depth + 1))
                    .collect::<Option<Vec<_>>>()
                    .map(Value::Tuple);
            }
            _ => {}
        }
        // A dotted name, maybe called.
        let Some(Tok::Ident(first)) = toks.first() else { return None };
        let mut name = first.clone();
        let mut i = 1;
        while let (Some(Tok::Op(dot)), Some(Tok::Ident(part))) = (toks.get(i), toks.get(i + 1))
            && dot == "."
        {
            name.push('.');
            name.push_str(part);
            i += 2;
        }
        if i == toks.len() {
            return match name.as_str() {
                "True" => Some(Value::Bool(true)),
                "False" => Some(Value::Bool(false)),
                "None" => Some(Value::Null),
                _ => {
                    if let Some(value) = self.defines.get(&name) {
                        return self.eval_at(&tokenize(value).ok()?, depth + 1);
                    }
                    let base = name.strip_suffix(".padding")?;
                    match self.eval_at(&tokenize(base).ok()?, depth + 1)? {
                        Value::Borders { pad, .. } => {
                            Some(Value::Tuple(pad.iter().map(|v| Value::Int(*v)).collect()))
                        }
                        _ => None,
                    }
                }
            };
        }
        let [Tok::Open('('), args @ .., Tok::Close(')')] = &toks[i..] else { return None };
        let mut positional = Vec::new();
        let mut named = BTreeMap::new();
        for part in split_commas(args) {
            match part {
                [Tok::Ident(k), Tok::Op(eq), value @ ..] if eq == "=" => {
                    named.insert(k.clone(), self.eval_at(value, depth + 1));
                }
                _ => positional.push(self.eval_at(part, depth + 1)),
            }
        }
        let first = positional.first().cloned().flatten();
        let int = |v: Option<&Option<Value>>| match v {
            Some(Some(Value::Int(n))) => Some(*n),
            _ => None,
        };
        match name.as_str() {
            "_" | "__" | "_p" | "Image" => first,
            "Solid" => match first? {
                Value::Str(c) => Some(Value::Solid(c)),
                _ => None,
            },
            "Borders" => {
                let side = |n: usize| int(positional.get(n)).unwrap_or(0);
                let sides = [side(0), side(1), side(2), side(3)];
                let pad = |k: &str, n: usize| int(named.get(k)).unwrap_or(sides[n]);
                let pad = [pad("pad_left", 0), pad("pad_top", 1), pad("pad_right", 2), pad("pad_bottom", 3)];
                Some(Value::Borders { sides, pad })
            }
            "Frame" => {
                let Value::Str(image) = first? else { return None };
                let slice = match positional.get(1) {
                    Some(Some(Value::Borders { sides, .. })) => *sides,
                    _ => {
                        let left = int(positional.get(1)).or(int(named.get("left"))).unwrap_or(0);
                        let top = int(positional.get(2)).or(int(named.get("top"))).unwrap_or(left);
                        let right = int(positional.get(3)).or(int(named.get("right"))).unwrap_or(left);
                        let bottom = int(positional.get(4)).or(int(named.get("bottom"))).unwrap_or(top);
                        [left, top, right, bottom]
                    }
                };
                Some(Value::Frame { image, slice })
            }
            _ => None,
        }
    }

    pub(crate) fn gui(&self, name: &str) -> Option<Value> {
        self.eval(&format!("gui.{name}"))
    }

    /// The first of these files the game has, or the image of that name.
    pub(crate) fn find_image(&self, spec: &str, state: &str) -> Option<String> {
        let specs = if spec.contains("[prefix_]") {
            vec![spec.replace("[prefix_]", &format!("{state}_")), spec.replace("[prefix_]", "")]
        } else {
            vec![spec.to_string()]
        };
        specs.iter().find_map(|s| {
            [s.clone(), format!("images/{s}")]
                .into_iter()
                .find(|p| self.files.contains(p))
                .or_else(|| self.images.get(s).filter(|p| self.files.contains(*p)).cloned())
        })
    }

    /// The parent of a style: the one it names, or the name after the first `_`.
    fn parent(&self, name: &str) -> Option<String> {
        if let Some(p) = self.styles.get(name).and_then(|s| s.parent.clone()) {
            return Some(p);
        }
        match name.split_once('_') {
            Some((_, rest)) => Some(rest.to_string()),
            None => (name != "default").then(|| "default".to_string()),
        }
    }

    pub(crate) fn look(&self, style: &str) -> Look {
        let mut chain = vec![style.to_string()];
        while let Some(p) = self.parent(chain.last().unwrap()) {
            if chain.contains(&p) {
                break;
            }
            chain.push(p);
        }
        let mut look = Look::default();
        for name in chain.iter().rev() {
            for (key, value) in self.styles.get(name).map(|s| &s.props[..]).unwrap_or_default() {
                self.apply(&mut look, key, value);
            }
        }
        look
    }

    fn apply(&self, look: &mut Look, key: &str, value: &str) {
        if key == "properties" {
            self.gui_properties(look, value);
        } else if let Some(v) = self.eval(value) {
            look.set(key, v);
        } else if look.mentions(key) {
            // A value only the running game knows: better none than the parent's.
            look.unset(key);
        }
    }

    /// `properties gui.text_properties(...)`, `gui.button_properties(...)` and
    /// `gui.button_text_properties(...)`, as Ren'Py's 00gui.rpy builds them.
    fn gui_properties(&self, look: &mut Look, call: &str) {
        let Some((name, args)) = call.split_once('(') else { return };
        let args = args.trim_end_matches(')');
        let kind = args.split(',').next().map(str::trim).filter(|a| !a.contains('=') && !a.is_empty());
        let kind = kind.and_then(|k| match self.eval(k)? {
            Value::Str(s) => Some(s),
            _ => None,
        });
        match name.trim() {
            "gui.text_properties" | "gui.button_text_properties" => {
                if args.replace(' ', "").contains("accent=True")
                    && let Some(c) = self.gui("accent_color")
                {
                    look.set("color", c);
                }
                let prefix = kind.as_ref().map_or("text_".to_string(), |k| format!("{k}_text_"));
                if kind.is_some()
                    && let Some(a) = self.gui(&format!("{prefix}xalign"))
                {
                    look.set("xalign", a.clone());
                    look.set("text_align", a);
                }
                for state in ["", "idle_", "hover_"] {
                    for prop in ["font", "size", "color", "outlines", "bold", "italic"] {
                        if let Some(v) = self.gui(&format!("{prefix}{state}{prop}")) {
                            look.set(&format!("{state}{prop}"), v);
                        }
                    }
                }
            }
            "gui.button_properties" => {
                let Some(kind) = kind else { return };
                let borders = self.gui(&format!("{kind}_borders"));
                let slice = match borders.clone().or_else(|| self.gui("button_borders")) {
                    Some(Value::Borders { sides, .. }) => sides,
                    _ => [0; 4],
                };
                let short = kind.strip_suffix("_button").filter(|_| kind != "button");
                for state in ["idle", "hover"] {
                    let mut found = None;
                    if let Some(short) = short {
                        found =
                            self.find_image(&format!("gui/button/{short}_[prefix_]background.png"), state);
                    }
                    let found =
                        found.or_else(|| self.find_image("gui/button/[prefix_]background.png", state));
                    if let Some(image) = found {
                        look.set(&format!("{state}_background"), Value::Frame { image, slice });
                    }
                }
                if let Some(Value::Borders { pad, .. }) = borders {
                    look.set("padding", Value::Tuple(pad.iter().map(|v| Value::Int(*v)).collect()));
                }
                for (from, to) in [("width", "xsize"), ("height", "ysize")] {
                    if let Some(v @ Value::Int(_)) = self.gui(&format!("{kind}_{from}")) {
                        look.set(to, v);
                    }
                }
            }
            _ => {}
        }
    }
}

// Values and styles -----------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Int(i64),
    Float(f64),
    Bool(bool),
    Null,
    Str(String),
    Tuple(Vec<Value>),
    Borders { sides: [i64; 4], pad: [i64; 4] },
    Frame { image: String, slice: [i64; 4] },
    Solid(String),
}

impl Value {
    fn number(&self) -> Option<f64> {
        match self {
            Value::Int(v) => Some(*v as f64),
            Value::Float(v) => Some(*v),
            _ => None,
        }
    }
}

/// Style properties, idle and hover, with Ren'Py's shorthands spelled out.
#[derive(Clone, Default)]
pub(crate) struct Look {
    pub(crate) idle: BTreeMap<String, Value>,
    pub(crate) hover: BTreeMap<String, Value>,
}

/// State prefixes the menu has no use for.
const OTHER_STATES: &[&str] = &["selected_", "insensitive_"];

impl Look {
    fn get(&self, key: &str) -> Option<&Value> {
        self.idle.get(key)
    }

    fn mentions(&self, key: &str) -> bool {
        self.idle.contains_key(key) || self.hover.contains_key(key)
    }

    fn unset(&mut self, key: &str) {
        self.idle.remove(key);
        self.hover.remove(key);
    }

    fn set(&mut self, key: &str, value: Value) {
        if OTHER_STATES.iter().any(|p| key.starts_with(p)) {
            return;
        }
        let (key, idle, hover) = if let Some(k) = key.strip_prefix("idle_") {
            (k, true, false)
        } else if let Some(k) = key.strip_prefix("hover_") {
            (k, false, true)
        } else {
            (key, true, true)
        };
        for (name, v) in expand(key, value) {
            if idle {
                self.idle.insert(name.clone(), v.clone());
            }
            if hover {
                self.hover.insert(name, v);
            }
        }
    }
}

/// `align`, `pos`, `padding` and the other shorthands as the properties they set.
fn expand(key: &str, value: Value) -> Vec<(String, Value)> {
    let items = match &value {
        Value::Tuple(v) => v.clone(),
        v => vec![v.clone()],
    };
    let at = |i: usize| items.get(i % items.len().max(1)).cloned().unwrap_or(Value::Null);
    let fraction = |v: Value| v.number().map_or(v, Value::Float);
    let pair = |a: &str, b: &str| vec![(a.to_string(), at(0)), (b.to_string(), at(1))];
    let sides = |what: &str, order: [usize; 4]| {
        ["left", "top", "right", "bottom"]
            .iter()
            .zip(order)
            .map(|(side, i)| (format!("{side}_{what}"), at(i)))
            .collect::<Vec<_>>()
    };
    match key {
        "xalign" => {
            vec![("xpos".into(), fraction(value.clone())), ("xanchor".into(), fraction(value.clone()))]
        }
        "yalign" => {
            vec![("ypos".into(), fraction(value.clone())), ("yanchor".into(), fraction(value.clone()))]
        }
        "align" => [expand("xalign", at(0)), expand("yalign", at(1))].concat(),
        "anchor" => pair("xanchor", "yanchor"),
        "pos" => pair("xpos", "ypos"),
        "offset" => pair("xoffset", "yoffset"),
        "xysize" => pair("xsize", "ysize"),
        "xcenter" => vec![("xpos".into(), value.clone()), ("xanchor".into(), Value::Float(0.5))],
        "ycenter" => vec![("ypos".into(), value.clone()), ("yanchor".into(), Value::Float(0.5))],
        "area" => vec![
            ("xpos".into(), at(0)),
            ("ypos".into(), at(1)),
            ("xsize".into(), at(2)),
            ("ysize".into(), at(3)),
        ],
        // (all), (x, y) or (left, top, right, bottom).
        "padding" => sides("padding", if items.len() == 2 { [0, 1, 0, 1] } else { [0, 1, 2, 3] }),
        "margin" => sides("margin", if items.len() == 2 { [0, 1, 0, 1] } else { [0, 1, 2, 3] }),
        "xpadding" => vec![("left_padding".into(), value.clone()), ("right_padding".into(), value.clone())],
        "ypadding" => vec![("top_padding".into(), value.clone()), ("bottom_padding".into(), value.clone())],
        _ => vec![(key.to_string(), value.clone())],
    }
}

// The screen ------------------------------------------------------------------------------

/// A screen statement: its line without the `:`, and its block.
#[derive(Clone)]
struct Node {
    head: String,
    line: usize,
    children: Vec<Node>,
}

fn opens_block(text: &str) -> (&str, bool) {
    match text.trim_end().strip_suffix(':') {
        Some(head) => (head.trim_end(), true),
        None => (text.trim_end(), false),
    }
}

fn tree(lines: &[Line]) -> Vec<Node> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let next = block_end(lines, i, lines.len());
        let head = opens_block(&lines[i].text).0.to_string();
        out.push(Node { head, line: lines[i].no, children: tree(&lines[i + 1..next]) });
        i = next;
    }
    out
}

/// Splits at spaces outside brackets and strings, as the screen language reads them.
pub(crate) fn words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let (mut depth, mut in_string, mut escaped) = (0i32, None, false);
    for c in s.chars() {
        if let Some(q) = in_string {
            word.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                in_string = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => in_string = Some(c),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            c if c.is_whitespace() && depth <= 0 => {
                if !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                }
                continue;
            }
            _ => {}
        }
        word.push(c);
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
enum Action {
    Start,
    Open(&'static str),
    Quit,
}

#[derive(Clone)]
enum Kind {
    /// `hbox` (Some(true)), `vbox` (Some(false)), `frame` and `fixed` (None).
    Group {
        row: Option<bool>,
        children: Vec<Item>,
    },
    TextButton {
        label: String,
        text: Box<Look>,
        action: Action,
    },
    ImageButton {
        idle: String,
        hover: Option<String>,
        action: Action,
    },
    Text {
        label: String,
    },
    Image {
        path: String,
    },
    Fill {
        color: String,
    },
    Space,
}

#[derive(Clone)]
struct Item {
    kind: Kind,
    look: Look,
    /// A Luau condition the widget shows under.
    cond: Option<String>,
    /// Whether the game styled this button beyond what Ren'Py generates.
    own_look: bool,
    line: usize,
    file: String,
}

#[derive(Clone)]
struct Context {
    prefix: Option<String>,
    cond: Option<String>,
    file: String,
    depth: usize,
}

/// Statements that put something (or decide what is put) on the screen.
const STATEMENTS: &[&str] = &[
    "hbox",
    "vbox",
    "frame",
    "fixed",
    "textbutton",
    "imagebutton",
    "text",
    "add",
    "null",
    "if",
    "elif",
    "else",
    "use",
    "has",
    "for",
    "button",
    "grid",
    "vpgrid",
    "viewport",
    "side",
    "window",
    "imagemap",
    "bar",
    "vbar",
    "input",
    "label",
    "key",
    "on",
    "timer",
    "default",
    "python",
    "showif",
    "mousearea",
    "transclude",
    "$",
];

/// Screen and widget settings with nothing to show.
const IGNORED: &[&str] = &["tag", "zorder", "modal", "predict", "roll_forward", "layer", "pass", "id"];

/// Style properties that change nothing the menu shows.
const QUIET: &[&str] = &["size_group", "activate_sound", "hover_sound", "focus_mask", "properties"];

/// The properties the menu is built from, without their state prefix.
const KNOWN: &[&str] = &[
    "align",
    "anchor",
    "area",
    "background",
    "bold",
    "bottom_padding",
    "color",
    "font",
    "italic",
    "left_padding",
    "offset",
    "outlines",
    "padding",
    "pos",
    "right_padding",
    "size",
    "spacing",
    "text_align",
    "top_padding",
    "underline",
    "xalign",
    "xanchor",
    "xcenter",
    "xfill",
    "xmaximum",
    "xminimum",
    "xoffset",
    "xpadding",
    "xpos",
    "xsize",
    "xysize",
    "yalign",
    "yanchor",
    "ycenter",
    "yfill",
    "ymaximum",
    "yminimum",
    "yoffset",
    "ypadding",
    "ypos",
    "ysize",
];

/// Whether the menu does something with a property (selected and insensitive looks aside).
fn known(key: &str) -> bool {
    if QUIET.contains(&key) || OTHER_STATES.iter().any(|p| key.starts_with(p)) {
        return true;
    }
    let base = key.strip_prefix("idle_").or_else(|| key.strip_prefix("hover_")).unwrap_or(key);
    KNOWN.contains(&base)
}

struct Walk<'a> {
    defs: &'a Defs,
    screens: BTreeSet<String>,
    notes: Vec<Note>,
}

impl Walk<'_> {
    fn note(&mut self, file: &str, line: usize, message: impl Into<String>) {
        let note = Note { file: file.to_string(), line, message: format!("main menu: {}", message.into()) };
        if !self.notes.iter().any(|n| n.message == note.message) {
            self.notes.push(note);
        }
    }

    fn screen(&mut self, name: &str, mut cx: Context, out: &mut Vec<Item>) -> bool {
        let defs = self.defs;
        let Some(screen) = defs.screens.get(name) else { return false };
        self.screens.insert(name.to_string());
        cx.file = screen.file.clone();
        cx.depth += 1;
        self.block(&tree(&screen.body), cx, out);
        true
    }

    fn block(&mut self, nodes: &[Node], mut cx: Context, out: &mut Vec<Item>) {
        let mut i = 0;
        while i < nodes.len() {
            let node = &nodes[i];
            i += 1;
            let words = words(&node.head);
            let Some(first) = words.first().map(String::as_str) else { continue };
            match first {
                "hbox" | "vbox" | "frame" | "fixed" | "textbutton" | "imagebutton" | "text" | "add"
                | "null" => self.widget(node, &words, &cx, out),
                // `has vbox`: the rest of this block goes inside.
                "has" => {
                    let inside =
                        Node { head: words[1..].join(" "), line: node.line, children: nodes[i..].to_vec() };
                    self.widget(&inside, &words[1..], &cx, out);
                    break;
                }
                "if" => {
                    let mut chain = vec![node];
                    while nodes.get(i).is_some_and(|n| n.head.starts_with("elif ") || n.head == "else") {
                        chain.push(&nodes[i]);
                        i += 1;
                    }
                    self.condition(&chain, &cx, out);
                }
                "use" => {
                    let call = node.head["use".len()..].trim();
                    let name = call.split(['(', ' ']).next().unwrap_or("");
                    if call.contains('(') && !call.ends_with("()") {
                        self.note(&cx.file, node.line, format!("the arguments of `use {name}` were dropped"));
                    }
                    if cx.depth > 6 || !self.screen(name, cx.clone(), out) {
                        self.note(&cx.file, node.line, format!("`use {name}`: no such screen"));
                    }
                }
                "style_prefix" | "style_group" => cx.prefix = words.get(1).and_then(|w| self.string(w)),
                w if IGNORED.contains(&w) => {}
                w => self.note(&cx.file, node.line, format!("`{w}` was not converted")),
            }
        }
    }

    fn string(&self, word: &str) -> Option<String> {
        match self.defs.eval(word)? {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    fn condition(&mut self, chain: &[&Node], cx: &Context, out: &mut Vec<Item>) {
        let mut cx = cx.clone();
        for node in chain {
            let source = node.head.split_once(' ').map_or("True", |(_, c)| c.trim());
            let source = if node.head == "else" { "True" } else { source };
            match self.test(source) {
                Some(Test::Yes) => return self.block(&node.children, cx, out),
                Some(Test::No) => {}
                Some(Test::Runtime(lua)) => {
                    let mut branch = cx.clone();
                    branch.cond = Some(and(&cx.cond, &lua));
                    self.block(&node.children, branch, out);
                    cx.cond = Some(and(&cx.cond, &format!("not ({lua})")));
                }
                None => self.note(
                    &cx.file,
                    node.line,
                    format!("the condition `{source}` was taken as false (what it shows is left out)"),
                ),
            }
        }
    }

    fn test(&self, source: &str) -> Option<Test> {
        let source = source.trim();
        if let Some(rest) = source.strip_prefix("not ") {
            return match self.test(rest)? {
                Test::Yes => Some(Test::No),
                Test::No => Some(Test::Yes),
                Test::Runtime(lua) => Some(Test::Runtime(format!("not ({lua})"))),
            };
        }
        let compact = source.replace(' ', "").replace('\'', "\"");
        match compact.as_str() {
            "main_menu" => return Some(Test::Yes),
            "_in_replay" => return Some(Test::No),
            "renpy.variant(\"pc\")" => return Some(Test::Runtime("kulisa.window.can_quit".into())),
            _ => {}
        }
        // Ren'Py's own test for a desktop, in a browser too.
        if compact.starts_with("renpy.variant(\"pc\")") && compact.contains("renpy.variant(\"web\")") {
            return Some(Test::Runtime("kulisa.screen.profile == \"desktop\"".into()));
        }
        match self.defs.eval(source)? {
            Value::Bool(true) => Some(Test::Yes),
            Value::Bool(false) | Value::Null => Some(Test::No),
            _ => None,
        }
    }

    fn widget(&mut self, node: &Node, words: &[String], cx: &Context, out: &mut Vec<Item>) {
        let Some(kind) = words.first().map(String::as_str) else { return };
        if !["hbox", "vbox", "frame", "fixed", "textbutton", "imagebutton", "text", "add", "null"]
            .contains(&kind)
        {
            return self.note(&cx.file, node.line, format!("`{kind}` was not converted"));
        }
        let positional = usize::from(["textbutton", "text", "add"].contains(&kind)).min(words.len() - 1);
        let argument = words.get(1).filter(|_| positional == 1).map(String::as_str);

        // The widget's properties: on its line, and the lines of its block that are not
        // statements.
        let mut props: Vec<(String, String, usize)> = Vec::new();
        let mut inner = Vec::new();
        let pairs = |words: &[String], line: usize, props: &mut Vec<(String, String, usize)>| {
            for pair in words.chunks(2) {
                if let [k, v] = pair {
                    props.push((k.clone(), v.clone(), line));
                }
            }
        };
        pairs(&words[1 + positional..], node.line, &mut props);
        for child in &node.children {
            let words = self::words(&child.head);
            match words.first() {
                Some(w) if STATEMENTS.contains(&w.as_str()) => inner.push(child.clone()),
                Some(_) => pairs(&words, child.line, &mut props),
                None => {}
            }
        }
        let prop = |name: &str| props.iter().rev().find(|p| p.0 == name).map(|p| p.1.as_str());

        let mut cx = cx.clone();
        if let Some(p) = prop("style_prefix").or_else(|| prop("style_group")) {
            cx.prefix = self.string(p);
        }
        let suffix = match kind {
            "textbutton" => Some("button"),
            "imagebutton" => Some("image_button"),
            "add" => None,
            k => Some(k),
        };
        let named = prop("style").and_then(|s| self.string(s));
        let style = named.or_else(|| {
            let suffix = suffix?;
            Some(cx.prefix.as_ref().map_or(suffix.to_string(), |p| format!("{p}_{suffix}")))
        });
        let mut look = style.as_deref().map_or_else(Look::default, |s| self.defs.look(s));
        let text_style = style.as_ref().map(|s| format!("{s}_text"));
        let mut text = Look::default();
        if kind == "textbutton" {
            let named = prop("text_style").and_then(|s| self.string(s));
            text = self.defs.look(&named.or_else(|| text_style.clone()).unwrap_or_default());
        }

        // What the game set itself, on the widget or in the styles of its own prefix.
        let styled = |name: &Option<String>| {
            name.as_ref()
                .filter(|n| n.as_str() != "button" && n.as_str() != "button_text")
                .and_then(|n| self.defs.styles.get(n))
                .is_some_and(|s| s.props.iter().any(|(k, _)| !QUIET.contains(&k.as_str())))
        };
        let mut own_look = styled(&style) || styled(&text_style);
        let with_text = text_style.as_ref().filter(|_| kind == "textbutton");
        for name in style.iter().chain(with_text).filter(|n| *n != "button" && *n != "button_text") {
            let defs = self.defs;
            for (key, value) in defs.styles.get(name).map(|s| &s.props[..]).unwrap_or_default() {
                let lost = !known(key) || (key != "properties" && defs.eval(value).is_none());
                if lost && !QUIET.contains(&key.as_str()) {
                    self.note(&cx.file, node.line, format!("style `{name}`: `{key} {value}` was dropped"));
                }
            }
        }

        let mut action = None;
        for (key, value, line) in &props {
            match key.as_str() {
                "action" | "clicked" => action = Some((value.clone(), *line)),
                "style" | "style_prefix" | "style_group" | "text_style" => {}
                "idle" | "hover" | "auto" if kind == "imagebutton" => {}
                "at" => self.note(&cx.file, *line, "animations (`at`) were dropped"),
                k if IGNORED.contains(&k) => {}
                k => {
                    if !QUIET.contains(&k) {
                        own_look = true;
                    }
                    let of_text = k.strip_prefix("text_").filter(|_| kind == "textbutton");
                    let name = of_text.unwrap_or(match (kind, k) {
                        ("null", "width") => "xsize",
                        ("null", "height") => "ysize",
                        _ => k,
                    });
                    if !known(name) || self.defs.eval(value).is_none() {
                        self.note(&cx.file, *line, format!("`{k} {value}` was dropped"));
                    }
                    let target = if of_text.is_some() { &mut text } else { &mut look };
                    self.defs.apply(target, name, value);
                }
            }
        }

        let item = |kind: Kind, look: Look| Item {
            kind,
            look,
            cond: cx.cond.clone(),
            own_look,
            line: node.line,
            file: cx.file.clone(),
        };
        match kind {
            "hbox" | "vbox" | "frame" | "fixed" => {
                let mut children = Vec::new();
                // Conditions on the group hold for what is in it.
                self.block(&inner, Context { cond: None, ..cx.clone() }, &mut children);
                let row = match kind {
                    "hbox" => Some(true),
                    "vbox" => Some(false),
                    _ => None,
                };
                out.push(item(Kind::Group { row, children }, look));
            }
            "textbutton" => {
                let Some(label) = argument.and_then(|a| self.string(a)) else {
                    return self.note(
                        &cx.file,
                        node.line,
                        format!("a button with a computed label was left out: `{}`", node.head),
                    );
                };
                let label = self.label(&label, &cx.file, node.line);
                if let Some(action) = self.action(action, &label, &cx.file, node.line) {
                    out.push(item(Kind::TextButton { label, text: Box::new(text), action }, look));
                }
            }
            "imagebutton" => {
                let auto = prop("auto").and_then(|a| self.string(a));
                let image = |walk: &Self, state: &str| {
                    let spec = prop(state)
                        .and_then(|s| walk.string(s))
                        .or_else(|| auto.as_ref().map(|a| a.replace("%s", state)))?;
                    walk.defs.find_image(&spec, state)
                };
                let Some(idle) = image(self, "idle") else {
                    return self.note(&cx.file, node.line, "an image button without an image file");
                };
                let hover = image(self, "hover");
                if let Some(action) = self.action(action, &idle, &cx.file, node.line) {
                    out.push(item(Kind::ImageButton { idle, hover, action }, look));
                }
            }
            "text" => {
                let Some(label) = argument.and_then(|a| self.string(a)) else {
                    let shown = argument.unwrap_or("");
                    return self.note(&cx.file, node.line, format!("computed text was left out: `{shown}`"));
                };
                let label = self.label(&label, &cx.file, node.line);
                out.push(item(Kind::Text { label }, look));
            }
            "add" => {
                let value = argument.and_then(|a| self.defs.eval(a));
                // The template's stage already shows the main menu's background.
                if value.is_some() && value == self.defs.gui("main_menu_background") {
                    return;
                }
                let spec = match value {
                    Some(Value::Solid(color)) => {
                        if let Some(color) = color_of(&color) {
                            out.push(item(Kind::Fill { color }, look));
                        }
                        return;
                    }
                    Some(Value::Str(s)) => Some(s),
                    _ => None,
                };
                match spec.as_deref().and_then(|s| self.defs.find_image(s, "idle")) {
                    Some(path) => out.push(item(Kind::Image { path }, look)),
                    None => self.note(
                        &cx.file,
                        node.line,
                        format!("`add {}` was left out (not an image file)", argument.unwrap_or("")),
                    ),
                }
            }
            _ => out.push(item(Kind::Space, look)),
        }
    }

    /// A button's or text's words: Ren'Py's tags as markup, the game's name and version kept
    /// as `{name}` and `{version}`.
    fn label(&mut self, source: &str, file: &str, line: usize) -> String {
        // The game's name and version are the template's to fill in: keep them clear of the
        // text conversion, which does not take `config.` names.
        let mut text = source.to_string();
        for (name, mark) in [("config.name", "\u{1}"), ("config.version", "\u{2}")] {
            for flag in ["", "!t"] {
                text = text.replace(&format!("[{name}{flag}]"), mark);
            }
        }
        let (text, notes) = crate::text::say_text(&text);
        for n in notes {
            // Waits and pauses are for dialogue; what is lost here is worth saying.
            if n.contains("was dropped") || n.contains("plain text") {
                self.note(file, line, n);
            }
        }
        if text.replace("[[", "").contains('[') {
            self.note(file, line, format!("`{source}`: the `[...]` shows as written"));
        }
        text.replace("[[", "[").replace('\u{1}', "{name}").replace('\u{2}', "{version}").trim().to_string()
    }

    fn action(
        &mut self,
        action: Option<(String, usize)>,
        what: &str,
        file: &str,
        line: usize,
    ) -> Option<Action> {
        let Some((source, line)) = action else {
            self.note(file, line, format!("button `{what}` has no action and was left out"));
            return None;
        };
        // A list of actions: the first one the menu knows.
        let list = source.strip_prefix('[').and_then(|s| s.strip_suffix(']'));
        let parts = match list {
            Some(inner) => split_top(inner),
            None => vec![source.clone()],
        };
        let mut found = None;
        for part in &parts {
            let (name, args) = part.trim().split_once('(').unwrap_or((part.trim(), ""));
            let args = args.trim_end().strip_suffix(')').unwrap_or(args);
            let first = split_top(args).first().and_then(|a| self.string(a.trim()));
            let action = match name.trim() {
                "Start" => {
                    if !args.trim().is_empty() {
                        self.note(file, line, format!("`{part}` starts at the beginning"));
                    }
                    Action::Start
                }
                "Quit" => Action::Quit,
                "ShowMenu" => match first.as_deref() {
                    Some("load") => Action::Open("load"),
                    Some("preferences") => Action::Open("prefs"),
                    // Nothing to save yet; the game menu opens on loading.
                    other => {
                        let to = match other {
                            None | Some("save" | "file_load" | "file_slots") => "load",
                            _ => "prefs",
                        };
                        let wanted = other.map_or("`ShowMenu()`".to_string(), |o| format!("no `{o}` menu"));
                        self.note(file, line, format!("{wanted}: button `{what}` opens `{to}` instead"));
                        Action::Open(to)
                    }
                },
                "Continue" => {
                    self.note(file, line, format!("`Continue()`: button `{what}` opens the load menu"));
                    Action::Open("load")
                }
                _ => continue,
            };
            found = Some(action);
            break;
        }
        match &found {
            None => self.note(file, line, format!("button `{what}` was left out: `{source}`")),
            Some(_) if parts.len() > 1 => {
                self.note(file, line, format!("button `{what}`: only one action of `{source}` runs"));
            }
            Some(_) => {}
        }
        found
    }
}

enum Test {
    Yes,
    No,
    Runtime(String),
}

fn and(a: &Option<String>, b: &str) -> String {
    match a {
        Some(a) => format!("{a} and {b}"),
        None => b.to_string(),
    }
}

/// Splits at commas outside brackets and strings.
fn split_top(s: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let (mut depth, mut in_string) = (0i32, None);
    for c in s.chars() {
        match (in_string, c) {
            (Some(q), c) if c == q => in_string = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => in_string = Some(c),
            (None, '(' | '[' | '{') => depth += 1,
            (None, ')' | ']' | '}') => depth -= 1,
            (None, ',') if depth == 0 => {
                out.push(String::new());
                continue;
            }
            _ => {}
        }
        out.last_mut().unwrap().push(c);
    }
    out.retain(|p| !p.trim().is_empty());
    out
}

/// A Ren'Py color (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`) in a form Kulisa reads.
pub(crate) fn color_of(s: &str) -> Option<String> {
    let hex = s.strip_prefix('#')?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        3 | 6 | 8 => Some(s.to_lowercase()),
        4 => Some(format!("#{}", hex.chars().flat_map(|c| [c, c]).collect::<String>().to_lowercase())),
        _ => None,
    }
}

// Is it worth converting? -----------------------------------------------------------------

/// A button, the group it is in, and whether it is an image.
fn buttons<'a>(items: &'a [Item], group: Option<&'a Item>, out: &mut Vec<(&'a Item, Option<&'a Item>)>) {
    for item in items {
        match &item.kind {
            Kind::TextButton { .. } | Kind::ImageButton { .. } => out.push((item, group)),
            Kind::Group { children, .. } => buttons(children, Some(item), out),
            _ => {}
        }
    }
}

fn has_images(items: &[Item]) -> bool {
    items.iter().any(|i| match &i.kind {
        Kind::Image { .. } | Kind::Fill { .. } => true,
        Kind::Group { children, .. } => has_images(children),
        _ => false,
    })
}

/// Ren'Py's own layout: one column of unstyled text buttons, halfway down the left edge.
fn is_stock(items: &[Item], width: f64) -> bool {
    let mut all = Vec::new();
    buttons(items, None, &mut all);
    let Some(Some(group)) = all.first().map(|b| b.1) else { return false };
    let plain = all.iter().all(|(b, g)| {
        matches!(b.kind, Kind::TextButton { .. }) && !b.own_look && g.is_some_and(|g| std::ptr::eq(g, group))
    });
    let number = |key: &str| group.look.get(key).and_then(Value::number).unwrap_or(0.0);
    let left = number("xanchor") == 0.0 && number("xpos") <= width * 0.15;
    let middle = number("ypos") == 0.5 && number("yanchor") == 0.5;
    plain
        && matches!(group.kind, Kind::Group { row: Some(false), .. })
        && left
        && middle
        && !has_images(items)
}

// Luau ------------------------------------------------------------------------------------

struct Emit<'a> {
    walk: Walk<'a>,
    /// Fonts of the game the menu loads: path -> Luau name.
    fonts: BTreeMap<String, String>,
    files: BTreeSet<String>,
    started: bool,
    opens: bool,
}

/// What a widget is placed in: a row or column, or an area (of a size, if it is known).
#[derive(Clone, Copy)]
enum Parent {
    Stack,
    Area(Option<f64>, Option<f64>),
}

fn num(v: f64) -> String {
    let rounded = (v * 1000.0).round() / 1000.0;
    format!("{}", if rounded == 0.0 { 0.0 } else { rounded })
}

impl Emit<'_> {
    /// Copies a file of the game into the menu's folder; returns its path there.
    fn file(&mut self, path: &str) -> String {
        self.files.insert(path.to_string());
        format!("{FOLDER}/{path}")
    }

    /// Where the widget goes: Ren'Py's pos - anchor, as Kulisa's anchor and offset.
    fn place(&mut self, item: &Item, parent: Parent, props: &mut Vec<String>) {
        let look = &item.look;
        let mut anchor = [0.0, 0.0];
        let mut offset = [0.0, 0.0];
        let axes = [("x", 0), ("y", 1)];
        for (axis, i) in axes {
            if let Parent::Area(width, height) = parent {
                let size = if i == 0 { width } else { height };
                let pos = look.get(&format!("{axis}pos"));
                let at = look.get(&format!("{axis}anchor"));
                // A fraction of the widget, or pixels.
                let (fraction, pixels) = match at {
                    Some(Value::Float(f)) => (*f, 0.0),
                    Some(Value::Int(p)) => (0.0, *p as f64),
                    _ => (0.0, 0.0),
                };
                anchor[i] = fraction;
                // Kulisa puts anchor `a` at `a * (area - widget)`; Ren'Py at
                // `pos - a * widget`. The difference is `pos - a * area`.
                offset[i] = match (pos, size) {
                    (Some(Value::Float(p)), _) if *p == fraction => 0.0,
                    (Some(Value::Float(p)), Some(size)) => (p - fraction) * size,
                    (Some(Value::Int(p)), Some(size)) => *p as f64 - fraction * size,
                    (Some(Value::Int(p)), None) if fraction == 0.0 => *p as f64,
                    (None, _) if fraction == 0.0 => 0.0,
                    (None, Some(size)) => -fraction * size,
                    _ => {
                        self.walk.note(&item.file, item.line, "a position was approximated");
                        0.0
                    }
                } - pixels;
            }
            offset[i] += look.get(&format!("{axis}offset")).and_then(Value::number).unwrap_or(0.0);
        }
        if anchor != [0.0, 0.0] {
            props.push(format!("anchor = {{ {}, {} }}", num(anchor[0]), num(anchor[1])));
        }
        for (axis, i) in axes {
            if offset[i] != 0.0 {
                props.push(format!("{axis} = {}", num(offset[i])));
            }
        }
    }

    fn sizes(&self, look: &Look, props: &mut Vec<String>) {
        for (axis, name) in [("x", "width"), ("y", "height")] {
            if look.get(&format!("{axis}fill")) == Some(&Value::Bool(true)) {
                props.push(format!("{name} = \"100%\""));
            } else {
                match look.get(&format!("{axis}size")) {
                    Some(Value::Int(v)) => props.push(format!("{name} = {v}")),
                    Some(Value::Float(f)) => props.push(format!("{name} = \"{}%\"", num(f * 100.0))),
                    _ => {}
                }
            }
            for (renpy, kulisa) in [("minimum", "min"), ("maximum", "max")] {
                if let Some(Value::Int(v)) = look.get(&format!("{axis}{renpy}")) {
                    props.push(format!("{kulisa}_{name} = {v}"));
                }
            }
        }
    }

    fn padding(&self, look: &Look, props: &mut Vec<String>) {
        let side = |s: &str| look.get(&format!("{s}_padding")).and_then(Value::number).unwrap_or(0.0);
        let all = [side("top"), side("right"), side("bottom"), side("left")];
        if all != [0.0; 4] {
            let all: Vec<String> = all.iter().map(|v| num(*v)).collect();
            props.push(format!("padding = {{ {} }}", all.join(", ")));
        }
    }

    /// `background` and `hover_background`: colors, images and `Frame`s.
    fn background(&mut self, item: &Item, props: &mut Vec<String>) {
        let mut shown: Vec<(&str, String, [i64; 4])> = Vec::new();
        for (state, look) in [("idle", &item.look.idle), ("hover", &item.look.hover)] {
            let (spec, slice) = match look.get("background") {
                Some(Value::Str(s)) => (s.clone(), [0; 4]),
                Some(Value::Frame { image, slice }) => (image.clone(), *slice),
                Some(Value::Solid(c)) => (c.clone(), [0; 4]),
                _ => continue,
            };
            let value = if let Some(color) = color_of(&spec) {
                Some(color)
            } else {
                self.walk.defs.find_image(&spec, state).map(|p| self.file(&p))
            };
            match value {
                Some(v) => shown.push((state, v, slice)),
                None => self.walk.note(&item.file, item.line, format!("`{spec}` was not found")),
            }
        }
        let idle = shown.iter().find(|s| s.0 == "idle").cloned();
        if let Some((_, value, slice)) = &idle {
            props.push(format!("background = {}", quote(value)));
            if *slice != [0; 4] {
                let [l, t, r, b] = slice;
                props.push(format!("slice = {{ {l}, {t}, {r}, {b} }}"));
            }
        }
        if let Some((_, value, _)) = shown.iter().find(|s| s.0 == "hover")
            && idle.is_none_or(|i| i.1 != *value)
        {
            props.push(format!("hover_background = {}", quote(value)));
        }
    }

    fn translated(&self, label: &str) -> String {
        let mut args = Vec::new();
        if label.contains("{name}") {
            args.push("name = config.title");
        }
        if label.contains("{version}") {
            args.push("version = config.version");
        }
        match label {
            "{name}" => "t(config.title)".into(),
            "{version}" => "config.version".into(),
            _ if args.is_empty() => format!("t({})", quote(label)),
            _ => format!("t({}, {{ {} }})", quote(label), args.join(", ")),
        }
    }

    /// A `ui.text` with the look of `look`; `item` says where it came from.
    fn text(&mut self, label: &str, look: &Look, item: &Item, hovers: bool, extra: Vec<String>) -> String {
        let mut value = self.translated(label);
        for (style, tag) in [("bold", "b"), ("italic", "i")] {
            if look.get(style) == Some(&Value::Bool(true)) {
                value = format!("\"{{{tag}}}\" .. {value} .. \"{{/{tag}}}\"");
            }
        }
        let mut props = vec![format!("text = {value}")];
        let font = match look.get("font") {
            Some(Value::Str(f)) => self.walk.defs.files.contains(f).then(|| f.clone()),
            _ => None,
        };
        props.push(match font {
            Some(path) => {
                let next = format!("font{}", self.fonts.len() + 1);
                format!("font = {}", self.fonts.entry(path).or_insert(next))
            }
            None => "font = config.font".into(),
        });
        let size = look.get("size").and_then(Value::number).unwrap_or(22.0);
        props.push(format!("size = {}", num(size)));
        let color = |state: &BTreeMap<String, Value>| match state.get("color") {
            Some(Value::Str(c)) => color_of(c),
            _ => None,
        };
        let idle = color(&look.idle).unwrap_or_else(|| "#ffffff".into());
        props.push(format!("color = {}", quote(&idle)));
        if hovers
            && let Some(hover) = color(&look.hover)
            && hover != idle
        {
            props.push(format!("hover_color = {}", quote(&hover)));
        }
        match look.get("text_align").and_then(Value::number) {
            Some(a) if a >= 0.75 => props.push("align = \"right\"".into()),
            Some(a) if a >= 0.25 => props.push("align = \"center\"".into()),
            _ => {}
        }
        for (key, what) in [("outlines", "text outlines were"), ("underline", "underlining on hover was")] {
            if look.mentions(key) {
                self.walk.note(&item.file, item.line, format!("{what} not brought over"));
            }
        }
        props.extend(extra);
        format!("ui.text({{ {} }})", props.join(", "))
    }

    fn click(&mut self, action: &Action, props: &mut Vec<String>) {
        match action {
            Action::Start => {
                if !self.started {
                    self.started = true;
                    props.push("id = \"start\"".into());
                    props.push("autofocus = true".into());
                }
                props.push("on_click = actions.start".into());
            }
            Action::Open(section) => {
                self.opens = true;
                props.push(format!("on_click = open(\"{section}\")"));
            }
            Action::Quit => props.push("on_click = actions.quit".into()),
        }
    }

    /// One widget, as lines of Luau at `indent` levels.
    fn item(&mut self, item: &Item, parent: Parent, indent: usize, out: &mut Vec<String>) {
        let mut cond = item.cond.clone();
        let mut props = Vec::new();
        let mut children: Vec<String> = Vec::new();
        let pad = "    ".repeat(indent);
        let name = match &item.kind {
            Kind::Group { row, children: inner } => {
                self.place(item, parent, &mut props);
                self.sizes(&item.look, &mut props);
                self.padding(&item.look, &mut props);
                self.background(item, &mut props);
                // An empty box with nothing to show.
                if inner.is_empty() && !props.iter().any(|p| p.starts_with("background")) {
                    return;
                }
                let inside = if row.is_some() {
                    Parent::Stack
                } else {
                    let room = |axis: &str, a: &str, b: &str| {
                        let side = |s: &str| {
                            item.look.get(&format!("{s}_padding")).and_then(Value::number).unwrap_or(0.0)
                        };
                        match item.look.get(&format!("{axis}size")) {
                            Some(Value::Int(v)) => Some(*v as f64 - side(a) - side(b)),
                            _ => None,
                        }
                    };
                    Parent::Area(room("x", "left", "right"), room("y", "top", "bottom"))
                };
                if let Some(row) = row {
                    if let Some(gap) = item.look.get("spacing").and_then(Value::number)
                        && gap != 0.0
                    {
                        props.push(format!("gap = {}", num(gap)));
                    }
                    if let Some(align) = self.cross_align(inner, *row) {
                        props.push(format!("align = \"{align}\""));
                    }
                }
                for child in inner {
                    self.item(child, inside, indent + 1, &mut children);
                }
                match row {
                    Some(true) => "ui.row",
                    Some(false) => "ui.column",
                    None => "ui.box",
                }
            }
            Kind::TextButton { label, text, action } => {
                self.click(action, &mut props);
                self.place(item, parent, &mut props);
                self.sizes(&item.look, &mut props);
                self.padding(&item.look, &mut props);
                self.background(item, &mut props);
                let mut extra = Vec::new();
                let words = Item { look: (**text).clone(), ..item.clone() };
                self.place(&words, Parent::Area(None, None), &mut extra);
                let child = self.text(label, text, item, true, extra);
                children.push(format!("{pad}    {child},"));
                if *action == Action::Quit {
                    cond = Some(quit_condition(&cond));
                }
                "ui.button"
            }
            Kind::ImageButton { idle, hover, action } => {
                self.click(action, &mut props);
                self.place(item, parent, &mut props);
                self.sizes(&item.look, &mut props);
                self.padding(&item.look, &mut props);
                self.background(item, &mut props);
                let mut image = vec![format!("image = {}", quote(&self.file(idle)))];
                if let Some(hover) = hover {
                    image.push(format!("hover_image = {}", quote(&self.file(hover))));
                }
                children.push(format!("{pad}    ui.image({{ {} }}),", image.join(", ")));
                if *action == Action::Quit {
                    cond = Some(quit_condition(&cond));
                }
                "ui.button"
            }
            Kind::Text { label } => {
                let mut extra = Vec::new();
                self.place(item, parent, &mut extra);
                self.sizes(&item.look, &mut extra);
                let text = self.text(label, &item.look, item, false, extra);
                out.push(format!("{pad}{}{text},", guard(&cond)));
                return;
            }
            Kind::Image { path } => {
                props.push(format!("image = {}", quote(&self.file(path))));
                self.place(item, parent, &mut props);
                self.sizes(&item.look, &mut props);
                "ui.image"
            }
            Kind::Fill { color } => {
                props.push(format!("background = {}", quote(color)));
                self.place(item, parent, &mut props);
                props.push("width = \"100%\"".into());
                props.push("height = \"100%\"".into());
                "ui.box"
            }
            Kind::Space => {
                self.sizes(&item.look, &mut props);
                "ui.box"
            }
        };
        out.push(format!("{pad}{}{name}({{", guard(&cond)));
        out.extend(props.iter().map(|p| format!("{pad}    {p},")));
        out.extend(children);
        out.push(format!("{pad}}}),"));
    }

    /// The one alignment the children of a row or column ask for across it.
    fn cross_align(&mut self, children: &[Item], row: bool) -> Option<&'static str> {
        let key = if row { "yanchor" } else { "xanchor" };
        let all: Vec<f64> =
            children.iter().map(|c| c.look.get(key).and_then(Value::number).unwrap_or(0.0)).collect();
        let first = *all.first()?;
        if all.iter().any(|a| *a != first) {
            let at = &children[0];
            self.walk.note(&at.file, at.line, "widgets of a box that align differently start at its edge");
            return None;
        }
        // `size_group`: buttons as wide (in a row, as tall) as the largest of them.
        let grouped = children
            .iter()
            .all(|c| matches!(c.kind, Kind::TextButton { .. }) && c.look.get("size_group").is_some());
        match first {
            a if a >= 0.75 => Some("end"),
            a if a >= 0.25 => Some("center"),
            _ => grouped.then_some("stretch"),
        }
    }
}

fn guard(cond: &Option<String>) -> String {
    cond.as_ref().map_or(String::new(), |c| format!("{c} and "))
}

/// Quit buttons show only where the game can quit (not on phones or in browsers).
fn quit_condition(cond: &Option<String>) -> String {
    const CAN: &str = "kulisa.window.can_quit";
    match cond {
        Some(c) if c.contains(CAN) => c.clone(),
        c => and(c, CAN),
    }
}

/// Reads the game's main menu. `size` is the design resolution of the imported game.
pub(crate) fn convert(sources: &[(String, String)], files: &BTreeSet<String>, size: (u32, u32)) -> Outcome {
    let defs = Defs::read(sources, files);
    let nothing = Outcome { menu: None, screens: BTreeSet::new(), notes: Vec::new() };
    let Some(main) = defs.screens.get("main_menu") else { return nothing };
    let (file, line) = (main.file.clone(), main.line);
    let mut walk = Walk { defs: &defs, screens: BTreeSet::new(), notes: Vec::new() };
    let mut items = Vec::new();
    let cx = Context { prefix: None, cond: None, file: file.clone(), depth: 0 };
    walk.screen("main_menu", cx, &mut items);
    let (width, height) = (f64::from(size.0), f64::from(size.1));
    if is_stock(&items, width) {
        return nothing;
    }
    let mut all = Vec::new();
    buttons(&items, None, &mut all);
    let starts = all.iter().any(|(b, _)| {
        matches!(
            b.kind,
            Kind::TextButton { action: Action::Start, .. } | Kind::ImageButton { action: Action::Start, .. }
        )
    });
    if !starts {
        walk.note(&file, line, "the template's menu is used: no button the import can read starts the game");
        return Outcome { notes: walk.notes, ..nothing };
    }

    let mut emit =
        Emit { walk, fonts: BTreeMap::new(), files: BTreeSet::new(), started: false, opens: false };
    let mut body = Vec::new();
    for item in &items {
        emit.item(item, Parent::Area(Some(width), Some(height)), 2, &mut body);
    }

    let mut luau = String::from(
        "-- The main menu, from the Ren'Py game's `screen main_menu()`. Positions are pixels of the\n\
         -- design resolution, as Ren'Py's were. The background is `config.menu_background`.\n\n\
         local actions = require(\"game/actions\")\n\
         local config = require(\"game/config\")\n\n\
         local ui = kulisa.ui\n\
         local t = kulisa.t\n",
    );
    if !emit.fonts.is_empty() {
        luau.push('\n');
        let mut fonts: Vec<(String, String)> = emit.fonts.clone().into_iter().collect();
        fonts.sort_by(|a, b| a.1.cmp(&b.1));
        for (path, name) in fonts {
            let path = emit.file(&path);
            luau.push_str(&format!("local {name} = kulisa.load_font({})[1]\n", quote(&path)));
        }
    }
    if emit.opens {
        luau.push_str(
            "\nlocal function open(section: string)\n    return function()\n        \
             actions.open_menu(section)\n    end\nend\n",
        );
    }
    luau.push_str("\nui.screen(\"main_menu\", function()\n    return ui.box({\n");
    for line in body {
        luau.push_str(&line);
        luau.push('\n');
    }
    luau.push_str("    })\nend, { z = 150, modal = true, area = \"design\" })\n\nreturn {}\n");

    let copies = emit.files.iter().map(|f| (f.clone(), format!("{FOLDER}/{f}"))).collect();
    let mut walk = emit.walk;
    let used: Vec<&str> = walk.screens.iter().map(String::as_str).filter(|s| *s != "main_menu").collect();
    let used = if used.is_empty() { String::new() } else { format!(" (with `{}`)", used.join("`, `")) };
    walk.note(&file, line, format!("`screen main_menu`{used} was converted; compare it with the original"));
    Outcome { menu: Some(Converted { luau, files: copies }), screens: walk.screens, notes: walk.notes }
}
