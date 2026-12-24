//! Ren'Py's animations (ATL) as the story's movement: the blocks of `show` and `scene`, and the
//! game's `transform`s, become steps like `pos_x 0.7 over 0.5 out_sine`.
//!
//! A block is played on paper first: what starts when and how long it takes, with `parallel`s side
//! by side, counted loops written out and other transforms put in. That is then written as steps,
//! one line per moment.

use std::collections::{BTreeMap, BTreeSet};

use crate::expr::{Tok, tokenize};
use crate::transitions::Played;
use crate::{KULISA_KEYWORDS, Line, block_end, is_ident};

/// A value in a script. Of a position, whole numbers are pixels and fractions are shares.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Val {
    Int(f64),
    Float(f64),
    Str(String),
    List(Vec<Val>),
}

impl Val {
    pub(crate) fn number(&self) -> Option<f64> {
        match self {
            Val::Int(n) | Val::Float(n) => Some(*n),
            _ => None,
        }
    }

    /// Of a position, as a share of `size`.
    fn share(&self, size: f64) -> f64 {
        let n = self.number().unwrap_or(0.0);
        // `1280 / 2` is a whole number in old games (Python 2), and no one means 640 screens.
        if matches!(self, Val::Int(_)) || n.abs() > 10.0 { n / size } else { n }
    }
}

type Vars = BTreeMap<String, Val>;

/// Properties of Ren'Py's by name, one each (`xalign` sets `xpos` and `xanchor`).
type Values = BTreeMap<&'static str, Val>;

/// A pose of the story: `pos_x`, `opacity` and so on.
type Pose = BTreeMap<&'static str, f64>;

/// The note about something that turns and does not stand at its middle.
pub(crate) const TURNS: &str =
    "something turns around the point it stands on; in Ren'Py it is around its middle";

const BESIDE: &str = "a movement that repeats beside others with another length was left out";

/// How many movements the import writes for one animation. More than that no one could read.
const MOST: usize = 200;

/// What the blocks of a game can use.
#[derive(Debug)]
pub(crate) struct Scope {
    /// The folder of the game, for the size of an image.
    pub game: std::path::PathBuf,
    /// The screen, in pixels.
    pub size: (f64, f64),
    pub transforms: BTreeMap<String, Transform>,
    /// The game's `define`s, as written.
    pub defines: BTreeMap<String, String>,
    pub functions: BTreeMap<String, Function>,
    /// Transitions that one call made, like Ren'Py's `moveinleft` and so on.
    pub families: BTreeMap<String, Played>,
    /// The game's own easings (`@renpy.atl_warper`), which are Python.
    pub warpers: BTreeSet<String>,
}

impl Default for Scope {
    fn default() -> Self {
        Self {
            game: Default::default(),
            size: (1920.0, 1080.0),
            transforms: Default::default(),
            defines: Default::default(),
            functions: Default::default(),
            families: Default::default(),
            warpers: Default::default(),
        }
    }
}

/// A `transform` of the game.
#[derive(Clone, Debug, Default)]
pub(crate) struct Transform {
    params: Vec<(String, Vec<Tok>)>,
    lines: Vec<Line>,
    pub file: String,
    pub line: usize,
}

/// A function of the game that does nothing but return something.
#[derive(Clone, Debug)]
pub(crate) struct Function {
    params: Vec<(String, Vec<Tok>)>,
    body: Vec<Tok>,
}

impl Function {
    /// What it returns for `args`, as code.
    pub(crate) fn returns(&self, args: &[&[Tok]]) -> Vec<Tok> {
        let mut given: BTreeMap<&str, &[Tok]> =
            self.params.iter().map(|(p, d)| (p.as_str(), &d[..])).collect();
        for (i, arg) in args.iter().enumerate() {
            match arg {
                [Tok::Ident(p), Tok::Op(eq), value @ ..] if eq == "=" => _ = given.insert(p, value),
                arg => given.extend(self.params.get(i).map(|(p, _)| (p.as_str(), *arg))),
            }
        }
        let mut out = Vec::new();
        for (i, t) in self.body.iter().enumerate() {
            // Not the name in `time_warp=time_warp`.
            let keyword = self.body.get(i + 1) == Some(&Tok::Op("=".into()));
            match t {
                Tok::Ident(p) if !keyword && given.contains_key(p.as_str()) => {
                    out.extend_from_slice(given[p.as_str()])
                }
                t => out.push(t.clone()),
            }
        }
        out
    }
}

/// The parameters of `name(a, b=0.5)`, with their defaults.
fn parameters(toks: &[Tok]) -> Vec<(String, Vec<Tok>)> {
    let [Tok::Ident(_), Tok::Open('('), rest @ ..] = toks else { return Vec::new() };
    let read = |item: &[Tok]| match item {
        [Tok::Ident(p)] => Some((p.clone(), Vec::new())),
        [Tok::Ident(p), Tok::Op(_), default @ ..] => Some((p.clone(), default.to_vec())),
        _ => None,
    };
    arguments(rest).into_iter().filter_map(read).collect()
}

/// Ren'Py's own places: xpos, ypos, xanchor, yanchor.
pub(crate) const PLACES: &[(&str, [f64; 4])] = &[
    ("left", [0.0, 1.0, 0.0, 1.0]),
    ("center", [0.5, 1.0, 0.5, 1.0]),
    ("right", [1.0, 1.0, 1.0, 1.0]),
    ("topleft", [0.0, 0.0, 0.0, 0.0]),
    ("top", [0.5, 0.0, 0.5, 0.0]),
    ("topright", [1.0, 0.0, 1.0, 0.0]),
    ("truecenter", [0.5, 0.5, 0.5, 0.5]),
    ("offscreenleft", [0.0, 1.0, 1.0, 1.0]),
    ("offscreenright", [1.0, 1.0, 0.0, 1.0]),
];

const PLACE: [&str; 4] = ["xpos", "ypos", "xanchor", "yanchor"];

/// How something stands that no one has moved.
const START: [(&str, f64); 10] = [
    ("pos_x", 0.5),
    ("pos_y", 1.0),
    ("anchor_x", 0.5),
    ("anchor_y", 1.0),
    ("x", 0.0),
    ("y", 0.0),
    ("scale_x", 1.0),
    ("scale_y", 1.0),
    ("rotation", 0.0),
    ("opacity", 1.0),
];

/// Whether a value of a pose is one that places set.
fn of_place(value: &str) -> bool {
    value.starts_with("pos_") || value.starts_with("anchor_")
}

/// Properties that change nothing one could see here.
const SILENT: &[&str] =
    &["subpixel", "rotate_pad", "transform_anchor", "nearest", "events", "show_cancels_hide"];

/// Properties that steps have no word for.
const LEFT_OUT: &[&str] = &[
    "additive",
    "alignaround",
    "anchorangle",
    "anchoraround",
    "anchorradius",
    "angle",
    "around",
    "blend",
    "blur",
    "corner1",
    "corner2",
    "crop",
    "crop_relative",
    "debug",
    "delay",
    "fit",
    "matrixanchor",
    "matrixcolor",
    "matrixtransform",
    "maxsize",
    "mesh",
    "mesh_pad",
    "orientation",
    "perspective",
    "point_to",
    "radius",
    "shader",
    "size",
    "xaround",
    "xanchoraround",
    "xpan",
    "xrotate",
    "xsize",
    "xtile",
    "xysize",
    "yaround",
    "yanchoraround",
    "ypan",
    "yrotate",
    "ysize",
    "ytile",
    "zpos",
    "zrotate",
    "zzoom",
];

/// What a property sets: with one number, or with a pair, what its two numbers set.
fn property(name: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    Some(match name {
        "xpos" | "xcenter" => (&["xpos"], &[]),
        "ypos" | "ycenter" => (&["ypos"], &[]),
        "xanchor" => (&["xanchor"], &[]),
        "yanchor" => (&["yanchor"], &[]),
        "xalign" => (&["xpos", "xanchor"], &[]),
        "yalign" => (&["ypos", "yanchor"], &[]),
        "xoffset" => (&["xoffset"], &[]),
        "yoffset" => (&["yoffset"], &[]),
        "zoom" => (&["zoom"], &[]),
        "xzoom" => (&["xzoom"], &[]),
        "yzoom" => (&["yzoom"], &[]),
        "alpha" => (&["alpha"], &[]),
        "rotate" => (&["rotate"], &[]),
        "pos" | "xycenter" => (&["xpos"], &["ypos"]),
        "anchor" => (&["xanchor"], &["yanchor"]),
        "align" => (&["xpos", "xanchor"], &["ypos", "yanchor"]),
        "offset" => (&["xoffset"], &["yoffset"]),
        _ => return None,
    })
}

/// A word that starts a property, or ends one.
fn starts_property(word: &str) -> bool {
    property(word).is_some()
        || SILENT.contains(&word)
        || LEFT_OUT.contains(&word)
        || ["with", "knot", "circles", "clockwise", "counterclockwise"].contains(&word)
        || word.starts_with("gl_")
        || word.starts_with("u_")
}

/// Reads tokens one after another.
struct Reader<'a> {
    toks: &'a [Tok],
    at: usize,
    scope: &'a Scope,
    vars: &'a Vars,
    /// How many `define`s it is in.
    depth: usize,
}

impl<'a> Reader<'a> {
    fn new(toks: &'a [Tok], scope: &'a Scope, vars: &'a Vars) -> Self {
        Self { toks, at: 0, scope, vars, depth: 0 }
    }

    fn peek(&self) -> Option<&'a Tok> {
        self.toks.get(self.at)
    }

    fn eat(&mut self, t: &Tok) -> bool {
        let is = self.peek() == Some(t);
        self.at += is as usize;
        is
    }

    fn op(&mut self, ops: &[&str]) -> Option<&'a str> {
        let Some(Tok::Op(op)) = self.peek() else { return None };
        ops.contains(&op.as_str()).then(|| {
            self.at += 1;
            op.as_str()
        })
    }

    /// An expression, as far as it goes. None when the import cannot tell its value.
    fn value(&mut self) -> Option<Val> {
        let mut a = self.product()?;
        while let Some(op) = self.op(&["+", "-"]) {
            a = math(op, a, self.product()?)?;
        }
        Some(a)
    }

    fn product(&mut self) -> Option<Val> {
        let mut a = self.atom()?;
        while let Some(op) = self.op(&["*", "/", "//", "%"]) {
            a = math(op, a, self.atom()?)?;
        }
        Some(a)
    }

    fn atom(&mut self) -> Option<Val> {
        let tok = self.peek()?;
        self.at += 1;
        match tok {
            Tok::Num(n) => {
                let v = n.parse().ok()?;
                Some(if n.contains(['.', 'e', 'E']) { Val::Float(v) } else { Val::Int(v) })
            }
            Tok::Str(s) => Some(Val::Str(s.clone())),
            Tok::Op(op) if op == "-" => math("-", Val::Int(0.0), self.atom()?),
            Tok::Op(op) if op == "+" => self.atom(),
            Tok::Open('(') => {
                let mut items = self.items()?;
                Some(if items.len() == 1 { items.remove(0) } else { Val::List(items) })
            }
            Tok::Ident(name) => {
                let mut name = name.clone();
                while let (Some(Tok::Op(dot)), Some(Tok::Ident(field))) =
                    (self.peek(), self.toks.get(self.at + 1))
                    && dot == "."
                {
                    name = format!("{name}.{field}");
                    self.at += 2;
                }
                if self.eat(&Tok::Open('(')) {
                    let v = self.items()?.first()?.number()?;
                    return match name.as_str() {
                        "absolute" | "int" => Some(Val::Int(v)),
                        "float" => Some(Val::Float(v)),
                        _ => None,
                    };
                }
                match name.as_str() {
                    "config.screen_width" => Some(Val::Int(self.scope.size.0)),
                    "config.screen_height" => Some(Val::Int(self.scope.size.1)),
                    // What an own value is made of is no parameter.
                    _ => self.vars.get(&name).cloned().or_else(|| {
                        let toks = tokenize(self.scope.defines.get(&name)?).ok()?;
                        let named = |t: &Tok| matches!(t, Tok::Ident(n) if *n == name);
                        let known = self.depth < 10 && !toks.iter().any(named);
                        known.then(|| self.scope.value_in(&toks, self.depth + 1))?
                    }),
                }
            }
            _ => None,
        }
    }

    /// The rest of a list, up to its closing bracket.
    fn items(&mut self) -> Option<Vec<Val>> {
        let mut items = Vec::new();
        while !matches!(self.peek()?, Tok::Close(_)) {
            items.push(self.value()?);
            self.eat(&Tok::Comma);
        }
        self.at += 1;
        Some(items)
    }

    /// Goes on to the next property.
    fn skip(&mut self) {
        let mut depth = 0;
        while let Some(t) = self.peek() {
            match t {
                Tok::Open(_) => depth += 1,
                Tok::Close(_) if depth == 0 => return,
                Tok::Close(_) => depth -= 1,
                Tok::Ident(w) if depth == 0 && starts_property(w) => return,
                Tok::Comma if depth == 0 => return,
                _ => {}
            }
            self.at += 1;
        }
    }
}

fn math(op: &str, a: Val, b: Val) -> Option<Val> {
    let (x, y) = (a.number()?, b.number()?);
    let v = match op {
        "+" => x + y,
        "-" => x - y,
        "*" => x * y,
        "/" if y != 0.0 => return Some(Val::Float(x / y)),
        "//" if y != 0.0 => (x / y).floor(),
        "%" if y != 0.0 => x.rem_euclid(y),
        _ => return None,
    };
    Some(if matches!((a, b), (Val::Int(_), Val::Int(_))) { Val::Int(v) } else { Val::Float(v) })
}

impl Scope {
    /// How big a PNG of the game is, in pixels.
    pub(crate) fn image_size(&self, file: &str) -> Option<(f64, f64)> {
        let mut paths = [self.game.join(file), self.game.join("images").join(file)].into_iter();
        let mut png = paths.find_map(|p| std::fs::File::open(p).ok())?;
        let mut start = [0; 24];
        std::io::Read::read_exact(&mut png, &mut start).ok()?;
        let number = |at: usize| start[at..at + 4].iter().fold(0.0, |n, b| n * 256.0 + f64::from(*b));
        (start.starts_with(b"\x89PNG") && number(16) * number(20) > 0.0).then(|| (number(16), number(20)))
    }

    /// The value of an expression outside of transforms.
    pub(crate) fn value(&self, toks: &[Tok]) -> Option<Val> {
        self.value_in(toks, 0)
    }

    /// The same for one in `depth` others: two names can be made of each other.
    fn value_in(&self, toks: &[Tok], depth: usize) -> Option<Val> {
        let vars = Vars::new();
        let mut r = Reader { depth, ..Reader::new(toks, self, &vars) };
        let v = r.value()?;
        r.peek().is_none().then_some(v)
    }

    /// Reads a `transform` of the game (its line without the word, and the lines of its block).
    pub(crate) fn add_transform(&mut self, head: &str, lines: &[Line], file: &str, line: usize) {
        let Ok(toks) = tokenize(head) else { return };
        let Some(Tok::Ident(name)) = toks.first() else { return };
        let t = Transform { params: parameters(&toks), lines: lines.to_vec(), file: file.into(), line };
        self.transforms.insert(name.clone(), t);
    }

    /// Reads `def name(...):` when its block only returns something.
    pub(crate) fn add_function(&mut self, head: &str, lines: &[Line]) {
        let code: Vec<&Line> = lines.iter().filter(|l| !l.is_comment()).collect();
        let [line] = code[..] else { return };
        let Some(body) = line.text.strip_prefix("return ") else { return };
        if let (Ok(toks), Ok(body)) = (tokenize(head), tokenize(body))
            && let Some(Tok::Ident(name)) = toks.first()
        {
            self.functions.insert(name.clone(), Function { params: parameters(&toks), body });
        }
    }

    /// `define far = Position(xpos=0.9)` and `Transform(...)` without a picture are transforms.
    pub(crate) fn add_define(&mut self, name: &str, value: &str, file: &str, line: usize) {
        if is_ident(name) && ["Position(", "Transform("].iter().any(|f| value.starts_with(f)) {
            let t = Transform {
                lines: vec![Line { no: line, indent: 0, text: value.into() }],
                file: file.into(),
                line,
                ..Default::default()
            };
            self.transforms.insert(name.into(), t);
        }
        self.defines.insert(name.into(), value.into());
    }

    /// The easing with a name of Ren'Py's, and whether it is only close.
    pub(crate) fn ease(&self, name: &str) -> Option<(&'static str, bool)> {
        Some(match name {
            "linear" => ("linear", false),
            "ease" => ("in_out_sine", false),
            "easein" => ("out_sine", false),
            "easeout" => ("in_sine", false),
            _ if self.warpers.contains(name) => ("linear", true),
            _ => {
                // Ren'Py's `in` slows down at the end, like `out` everywhere else.
                let (way, curve) = name.split_once('_')?;
                let way = ["easein", "easeout", "ease"].iter().position(|w| *w == way)?;
                match (curve, way) {
                    ("quad", _) => (["out_quad", "in_quad", "in_out_quad"][way], false),
                    ("cubic", _) => (["out_cubic", "in_cubic", "in_out_cubic"][way], false),
                    ("back", _) => (["out_back", "in_back", "in_out_back"][way], false),
                    ("elastic", 0) => ("out_elastic", false),
                    ("bounce", 0) => ("out_bounce", false),
                    ("quart" | "quint" | "expo" | "circ" | "elastic" | "bounce", _) => {
                        (["out_cubic", "in_cubic", "in_out_cubic"][way], true)
                    }
                    _ => return None,
                }
            }
        })
    }

    /// A transform of the game that the story can have by its name.
    fn named(&self, name: &str) -> Option<&Transform> {
        let t = self.transforms.get(name)?;
        let needs_value = t.params.iter().any(|(_, default)| default.is_empty());
        (is_ident(name) && !KULISA_KEYWORDS.contains(&name) && !needs_value).then_some(t)
    }

    /// What a place sets: one of Ren'Py's, or a `transform` of the game that only sets values.
    pub(crate) fn place(&self, name: &str) -> Option<Values> {
        self.place_in(name, &[])
    }

    /// The same for a name in the transforms `inside`.
    fn place_in(&self, name: &str, inside: &[String]) -> Option<Values> {
        if self.transforms.contains_key(name) {
            self.named(name)?;
            let mut player = Player { inside: inside.to_vec(), ..Player::new(self, false) };
            let track = player.call(name, &[], &Vars::new())?;
            return track.still().then(|| track.keys_with(self));
        }
        let (_, at) = PLACES.iter().find(|(n, _)| *n == name)?;
        Some(PLACE.iter().zip(at).map(|(k, v)| (*k, Val::Float(*v))).collect())
    }
}

/// The items of a call or list, split at its commas, up to its closing bracket.
pub(crate) fn arguments(toks: &[Tok]) -> Vec<&[Tok]> {
    let (mut out, mut depth, mut start, mut end) = (Vec::new(), 0, 0, toks.len());
    for (i, t) in toks.iter().enumerate() {
        match t {
            Tok::Open(_) => depth += 1,
            Tok::Close(_) if depth == 0 => {
                end = i;
                break;
            }
            Tok::Close(_) => depth -= 1,
            Tok::Comma if depth == 0 => {
                out.push(&toks[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&toks[start..end]);
    out.retain(|item| !item.is_empty());
    out
}

// Playing on paper ---------------------------------------------------------------------------

/// Values that are reached together, or a picture that shows.
#[derive(Clone, Debug, Default)]
struct Part {
    start: f64,
    /// 0 at once.
    time: f64,
    ease: &'static str,
    /// A place they go to; the `values` count on top of it.
    place: Option<String>,
    values: Values,
    picture: Option<Picture>,
}

/// A file, an image by name or a color, and the transition it comes with (as written).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Picture {
    pub image: String,
    pub with: Option<String>,
}

impl Part {
    /// What it sets.
    fn all(&self, scope: &Scope) -> Values {
        let mut all = self.place.as_ref().and_then(|p| scope.place(p)).unwrap_or_default();
        all.extend(self.values.clone());
        all
    }
}

/// What a block does.
#[derive(Clone, Debug, Default)]
struct Track {
    parts: Vec<Part>,
    /// When its last statement ends.
    end: f64,
    /// How often it plays from its start.
    times: u32,
    /// Where it goes back to at its end, for ever: the first part of that loop, and its start.
    again: Option<(usize, f64)>,
}

impl Track {
    /// Whether it only sets values, at once.
    fn still(&self) -> bool {
        let at_once = self.end == 0.0 && self.parts.iter().all(|p| p.time == 0.0);
        self.again.is_none() && at_once && !self.parts.is_empty()
    }

    fn keys_with(&self, scope: &Scope) -> Values {
        self.parts.iter().flat_map(|p| p.all(scope)).collect()
    }

    /// With a counted loop written out, as far as that goes.
    fn unrolled(mut self) -> Track {
        let rounds = (self.times as usize).min(MOST / self.parts.len().max(1)).max(1);
        let once = Track { times: 1, ..self.clone() };
        self.times = 1;
        for _ in 1..rounds {
            self.then(once.clone());
        }
        self
    }

    /// Whether `animate` can play it: it does not say where something stands.
    fn on_top(&self, scope: &Scope) -> bool {
        self.keys_with(scope).keys().all(|k| !PLACE.contains(k))
    }

    /// Takes out parts that do nothing any more, and a loop with nothing in it.
    fn tidy(&mut self) {
        let does = |p: &Part| p.picture.is_some() || p.place.is_some() || !p.values.is_empty();
        self.again = self.again.and_then(|(first, start)| {
            let first_left = self.parts[..first].iter().filter(|p| does(p)).count();
            self.parts[first..].iter().any(does).then_some((first_left, start))
        });
        self.parts.retain(does);
    }

    /// Takes the place out of a loop that stays there all the time.
    fn without_place(&mut self, scope: &Scope) -> Track {
        let places = |p: &Part| p.all(scope).keys().any(|k| PLACE.contains(k));
        let mut still = Track { times: 1, ..Default::default() };
        if self.again.is_some() && self.parts.iter().filter(|p| places(p)).all(|p| p.start + p.time == 0.0) {
            for p in self.parts.iter_mut().filter(|p| places(p)) {
                let (values, rest) =
                    std::mem::take(&mut p.values).into_iter().partition(|(k, _)| PLACE.contains(k));
                p.values = rest;
                still.parts.push(Part { place: p.place.take(), values, ..Default::default() });
            }
            self.tidy();
        }
        still
    }

    /// Plays `next` after what is there.
    fn then(&mut self, next: Track) {
        let mut next = next.unrolled();
        for p in &mut next.parts {
            p.start += self.end;
        }
        self.again = next.again.map(|(part, start)| (part + self.parts.len(), start + self.end));
        self.parts.append(&mut next.parts);
        self.end += next.end;
    }
}

struct Player<'a> {
    scope: &'a Scope,
    /// Whether to look for pictures, or for everything else.
    pictures: bool,
    notes: Vec<String>,
    /// Lines with something in them that was left out.
    left_out: Vec<String>,
    /// A loop that plays on top of everything else.
    beside: Option<Track>,
    /// When the block that plays now starts.
    start: f64,
    /// The transforms that play now, one inside the other, and all that were played.
    inside: Vec<String>,
    called: BTreeSet<String>,
}

impl<'a> Player<'a> {
    fn new(scope: &'a Scope, pictures: bool) -> Self {
        Self {
            scope,
            pictures,
            notes: Vec::new(),
            left_out: Vec::new(),
            beside: None,
            start: 0.0,
            inside: Vec::new(),
            called: BTreeSet::new(),
        }
    }

    fn note(&mut self, message: impl Into<String>) {
        let message = message.into();
        if !self.notes.contains(&message) {
            self.notes.push(message);
        }
    }

    /// Notes something that is left out, and keeps its line.
    fn drop(&mut self, line: &str, message: impl Into<String>) {
        self.note(message);
        if !line.is_empty() && self.left_out.last().is_none_or(|l| l != line) {
            self.left_out.push(line.to_string());
        }
    }

    /// Plays `next` after what is in `track`.
    fn then(&mut self, track: &mut Track, next: Track) {
        if next.times > 1 && next.parts.len() * next.times as usize > MOST {
            self.note(
                "a counted loop inside of other movement is too long to write out, so it plays fewer times",
            );
        }
        if track.parts.len() + next.parts.len() > MOST {
            self.note("an animation that is too long to write out was cut short");
        } else {
            track.then(next);
        }
    }

    /// Plays a block in the one that `track` is of, after what is there.
    fn inner(&mut self, lines: &[Line], vars: &Vars, looping: bool, track: &Track) -> Track {
        self.start += track.end;
        let inner = self.block(lines, vars, looping);
        self.start -= track.end;
        inner
    }

    /// Plays the lines of a block. `looping` says that it is in a loop.
    fn block(&mut self, lines: &[Line], vars: &Vars, looping: bool) -> Track {
        let mut track = Track { times: 1, ..Default::default() };
        let looping = looping || lines.iter().any(|l| l.text.starts_with("repeat"));
        let mut i = 0;
        // Nothing plays after a loop without an end.
        while i < lines.len() && track.again.is_none() {
            let next = block_end(lines, i, lines.len());
            let (line, inner) = (&lines[i], &lines[i + 1..next]);
            i = next;
            if line.is_comment() {
                continue;
            }
            let Ok(toks) = tokenize(&line.text) else {
                self.drop(&line.text, "an animation has something in it that the import cannot read");
                continue;
            };
            let number = |toks: &[Tok]| Reader::new(toks, self.scope, vars).value()?.number();
            let word = if let Some(Tok::Ident(w)) = toks.first() { w.as_str() } else { "" };
            // `parallel`, `choice` and `on` blocks in a row belong together.
            let mut blocks = vec![(line.text.as_str(), inner)];
            while ["parallel", "choice", "on"].contains(&word)
                && toks.last() == Some(&Tok::Colon)
                && i < lines.len()
                && lines[i].text.split([' ', ':']).next() == Some(word)
            {
                let next = block_end(lines, i, lines.len());
                blocks.push((lines[i].text.as_str(), &lines[i + 1..next]));
                i = next;
            }
            match word {
                "parallel" => {
                    let tracks = blocks.iter().map(|(_, b)| self.inner(b, vars, looping, &track)).collect();
                    let together = self.together(tracks, self.start + track.end == 0.0);
                    self.then(&mut track, together);
                }
                "block" => {
                    let block = self.inner(inner, vars, looping, &track);
                    self.then(&mut track, block);
                }
                // One block at random. In a loop, taking turns is what comes closest.
                "choice" if looping => {
                    self.note("random `choice`s take turns");
                    for (_, b) in &blocks {
                        let block = self.inner(b, vars, looping, &track);
                        self.then(&mut track, block);
                    }
                }
                "choice" => {
                    self.note("of a random `choice`, the first is taken");
                    let block = self.inner(blocks[0].1, vars, looping, &track);
                    self.then(&mut track, block);
                }
                // What happens when it shows. The rest is about screens, and about leaving.
                "on" => {
                    let on = |event: &str| blocks.iter().find(|(on, _)| on.contains(event));
                    let shows = on("show").or_else(|| on("default")).or_else(|| on("replace"));
                    if on("hide").is_some() {
                        self.note("what an animation does `on hide` was left out");
                    }
                    if let Some((_, b)) = shows {
                        let block = self.inner(b, vars, looping, &track);
                        self.then(&mut track, block);
                    }
                }
                // What takes no time repeats nothing. No line below it ever plays.
                "repeat" => {
                    match number(&toks[1..]) {
                        _ if track.end <= 0.0 || track.parts.is_empty() => {}
                        Some(n) => track.times = n.max(1.0) as u32,
                        None => track.again = Some((0, 0.0)),
                    }
                    break;
                }
                "pause" => track.end += number(&toks[1..]).unwrap_or(0.0),
                "time" => track.end = number(&toks[1..]).unwrap_or(track.end),
                "pass" | "event" | "animation" => {}
                "function" => {
                    self.drop(&line.text, "animations written in Python (`function`) were left out")
                }
                "contains" => self.drop(&line.text, "pictures in pictures (`contains`) were left out"),
                _ => {
                    // The properties can be in a block of their own.
                    let mut toks = toks;
                    if toks.last() == Some(&Tok::Colon) {
                        toks.pop();
                        toks.extend(inner.iter().flat_map(|l| tokenize(&l.text).unwrap_or_default()));
                    }
                    self.statement(&toks, vars, &line.text, &mut track);
                }
            }
        }
        track
    }

    /// Plays `linear 0.5 xpos 0.3`, `xpos 0.3`, `0.5`, `center`, `"eileen happy" with dissolve` and
    /// the like.
    fn statement(&mut self, toks: &[Tok], vars: &Vars, line: &str, track: &mut Track) {
        let scope = self.scope;
        let mut r = Reader::new(toks, scope, vars);
        let mut part = Part { start: track.end, ease: "linear", ..Default::default() };
        let warp = matches!(r.peek(), Some(Tok::Ident(w)) if w == "warp");
        r.at += warp as usize;
        if let Some(Tok::Ident(name)) = r.peek()
            && let Some((ease, close)) = scope.ease(name).or(warp.then_some(("linear", true)))
        {
            r.at += 1;
            if close {
                self.note(format!("the easing `{name}` became `{ease}`"));
            }
            part.ease = ease;
            match r.value().as_ref().and_then(Val::number) {
                Some(time) => part.time = time.max(0.0),
                None => {
                    self.drop(line, "the import cannot tell how long an animation takes, so it is at once");
                    r.skip();
                }
            }
        }
        while let Some(tok) = r.peek() {
            let start = r.at;
            match tok {
                Tok::Comma | Tok::Colon | Tok::Close(_) => r.at += 1,
                Tok::Ident(w) if SILENT.contains(&w.as_str()) => {
                    r.at += 1;
                    r.skip();
                }
                Tok::Ident(w) if w == "with" => {
                    let with = source(&toks[r.at + 1..]);
                    r.at = toks.len();
                    if let Some(p) = &mut part.picture {
                        p.with = Some(with);
                    }
                }
                Tok::Ident(w) if starts_property(w) => {
                    r.at += 1;
                    let Some((first, second)) = property(w) else {
                        r.skip();
                        self.drop(
                            line,
                            match w.as_str() {
                                "knot" => "curved paths (`knot`) go straight to their end".to_string(),
                                "circles" | "clockwise" | "counterclockwise" => {
                                    "movement in circles was left out".to_string()
                                }
                                _ => format!("`{w}` has no counterpart in steps, so it was left out"),
                            },
                        );
                        continue;
                    };
                    let mut v = r.value();
                    // `align 0.5, 1.0` is a pair as well.
                    if !second.is_empty()
                        && matches!(v, Some(Val::Int(_) | Val::Float(_)))
                        && r.eat(&Tok::Comma)
                    {
                        v = Some(Val::List(v.into_iter().chain(r.value()).collect()));
                    }
                    let pair = match (&v, second) {
                        (Some(Val::List(l)), [_, ..]) if l.len() == 2 => {
                            vec![(first, &l[0]), (second, &l[1])]
                        }
                        (Some(v), []) => vec![(first, v)],
                        _ => Vec::new(),
                    };
                    let mut known = !pair.is_empty();
                    for (names, v) in pair {
                        let v = match v {
                            Val::Str(s) => match s.as_str() {
                                "left" | "top" => Val::Float(0.0),
                                "center" => Val::Float(0.5),
                                "right" | "bottom" => Val::Float(1.0),
                                _ => {
                                    known = false;
                                    continue;
                                }
                            },
                            Val::List(_) => {
                                known = false;
                                continue;
                            }
                            // An alignment is always a share.
                            Val::Int(n) if w.ends_with("align") => Val::Float(*n),
                            v => v.clone(),
                        };
                        part.values.extend(names.iter().map(|n| (*n, v.clone())));
                        if w.ends_with("center") {
                            let anchor = if names[0] == "xpos" { "xanchor" } else { "yanchor" };
                            part.values.insert(anchor, Val::Float(0.5));
                        }
                    }
                    if !known {
                        r.at = start + 1;
                        r.skip();
                        if part.time == 0.0
                            || !matches!(toks.get(start + 1), Some(Tok::Ident(n)) if n == "None")
                        {
                            self.drop(
                                line,
                                format!("the import cannot tell a value of `{w}`, so it was left out"),
                            );
                        }
                    }
                }
                Tok::Ident(name)
                    if !vars.contains_key(name) && toks.get(r.at + 1) != Some(&Tok::Op(".".into())) =>
                {
                    r.at += 1;
                    let mut args: Vec<&[Tok]> = Vec::new();
                    if toks.get(r.at) == Some(&Tok::Open('(')) {
                        args = arguments(&toks[r.at + 1..]);
                        r.at += 1;
                        let mut depth = 1;
                        while depth > 0 && r.at < toks.len() {
                            match toks[r.at] {
                                Tok::Open(_) => depth += 1,
                                Tok::Close(_) => depth -= 1,
                                _ => {}
                            }
                            r.at += 1;
                        }
                    }
                    self.named(name, &args, vars, line, &mut part, track);
                }
                // A number waits, a string is a picture.
                _ => match r.value() {
                    Some(Val::Str(image)) => part.picture = Some(Picture { image, with: None }),
                    Some(Val::Int(n) | Val::Float(n)) if part.time == 0.0 => track.end += n.max(0.0),
                    _ => {
                        self.drop(line, "an animation has something in it that the import cannot read");
                        break;
                    }
                },
            }
            if r.at == start {
                r.at += 1;
            }
        }
        if part.picture.is_some() != self.pictures {
            (part.picture, part.place) = (None, None);
            part.values.clear();
        }
        let time = part.time;
        if part.picture.is_some() || part.place.is_some() || !part.values.is_empty() {
            track.parts.push(part);
        }
        track.end += time;
    }

    /// A name in a statement: a place, another transform, or a picture made of something.
    fn named(
        &mut self,
        name: &str,
        args: &[&[Tok]],
        vars: &Vars,
        line: &str,
        part: &mut Part,
        track: &mut Track,
    ) {
        let place = if name == "default" { "center" } else { name };
        if self.inside.iter().any(|n| n == name) {
            self.drop(line, format!("`{name}` plays itself, so that was left out"));
        } else if args.is_empty() && self.scope.place_in(place, &self.inside).is_some() {
            part.values.retain(|k, _| !PLACE.contains(k));
            part.place = Some(place.to_string());
        } else if self.scope.transforms.contains_key(name) {
            let known = self.left_out.len();
            let other = self.call(name, args, vars).unwrap_or_default();
            if self.left_out.len() > known {
                // This line is where something is missing, not one of the transform.
                self.left_out.truncate(known);
                self.left_out.push(line.to_string());
                self.left_out.dedup();
            }
            if other.still() {
                // In `linear 0.5 to(0.3)` its values are where it goes.
                part.values.extend(other.keys_with(self.scope));
            } else {
                self.then(track, other);
                part.start = track.end;
            }
        } else if ["Position", "Transform", "At"].contains(&name) {
            // `Transform("eileen happy", zoom=0.5)`: a picture, and properties.
            for arg in args {
                match arg {
                    [Tok::Ident(k), Tok::Op(eq), value @ ..] if eq == "=" => {
                        let toks: Vec<Tok> =
                            [Tok::Ident(k.clone())].into_iter().chain(value.to_vec()).collect();
                        let mut set = Track::default();
                        self.statement(&toks, vars, line, &mut set);
                        part.values.extend(set.keys_with(self.scope));
                    }
                    [Tok::Str(image)] => part.picture = Some(Picture { image: image.clone(), with: None }),
                    [Tok::Ident(n), Tok::Open('('), Tok::Str(color), ..] if n == "Solid" => {
                        part.picture = Some(Picture { image: color.clone(), with: None })
                    }
                    // What `At` puts on the picture.
                    [Tok::Ident(_), ..] => self.statement(arg, vars, line, track),
                    _ => {}
                }
            }
        } else if let [[Tok::Str(image), ..], ..] = args {
            // `Solid("#f00")` is a color; of others the first picture is what there is.
            if name != "Solid" {
                self.note(format!("`{name}(...)` became its first picture"));
            }
            part.picture = Some(Picture { image: image.clone(), with: None });
        } else if name == "reset" {
            part.values
                .extend([("xoffset", 0.0), ("yoffset", 0.0), ("rotate", 0.0)].map(|(k, v)| (k, Val::Int(v))));
            part.values.extend(["zoom", "xzoom", "yzoom", "alpha"].map(|k| (k, Val::Float(1.0))));
            part.place = Some("center".into());
        } else if name != "null" && name != "None" {
            self.drop(line, format!("`{name}` in animations is Python, so it was left out"));
        }
    }

    /// Plays a transform of the game.
    fn call(&mut self, name: &str, args: &[&[Tok]], vars: &Vars) -> Option<Track> {
        let t = self.scope.transforms.get(name)?;
        if self.inside.len() > 8 {
            return None;
        }
        let mut own = Vars::new();
        let scope = self.scope;
        let value = |toks: &[Tok]| Reader::new(toks, scope, vars).value();
        for (p, default) in &t.params {
            own.extend(value(default).map(|v| (p.clone(), v)));
        }
        let mut place = 0;
        for arg in args {
            match arg {
                [Tok::Ident(p), Tok::Op(eq), v @ ..] if eq == "=" => {
                    own.extend(value(v).map(|v| (p.clone(), v)));
                }
                arg => {
                    if let (Some((p, _)), Some(v)) = (t.params.get(place), value(arg)) {
                        own.insert(p.clone(), v);
                    }
                    place += 1;
                }
            }
        }
        self.inside.push(name.to_string());
        self.called.insert(name.to_string());
        let track = self.block(&t.lines, &own, false);
        self.inside.pop();
        Some(track)
    }

    /// Plays tracks at the same time. Where two change the same, the later one counts.
    /// `from_start` says that nothing comes before them.
    fn together(&mut self, tracks: Vec<Track>, from_start: bool) -> Track {
        let scope = self.scope;
        let mut tracks: Vec<Track> = tracks.into_iter().map(Track::unrolled).collect();
        let end = tracks.iter().map(|t| t.end).fold(0.0, f64::max);
        let mut later = BTreeSet::new();
        for t in tracks.iter_mut().rev() {
            let keys: Vec<&str> = t.keys_with(scope).into_keys().collect();
            for p in t.parts.iter_mut().filter(|p| p.time > 0.0) {
                let mut all = p.all(scope);
                if all.keys().any(|k| later.contains(k)) {
                    all.retain(|k, _| !later.contains(k));
                    (p.place, p.values) = (None, all);
                }
            }
            t.tidy();
            later.extend(keys);
        }
        tracks.retain(|t| !t.parts.is_empty());
        if tracks.iter().any(|t| t.again.is_some()) {
            tracks = self.apart(tracks, from_start);
        }
        let looped = tracks.iter().find(|t| t.again.is_some()).map(|t| (t.again.unwrap().1, t.end));
        let (mut before, mut parts) = (Vec::new(), Vec::new());
        for mut t in tracks {
            let of_loop =
                t.parts.split_off(t.again.map_or(if looped.is_some() { t.parts.len() } else { 0 }, |a| a.0));
            before.append(&mut t.parts);
            parts.extend(of_loop);
        }
        let order = |a: &Part, b: &Part| a.start.total_cmp(&b.start);
        before.sort_by(order);
        parts.sort_by(order);
        let again = looped.map(|(start, _)| (before.len(), start));
        before.append(&mut parts);
        Track { parts: before, end: looped.map_or(end, |l| l.1), times: 1, again }
    }

    /// Steps repeat all together, so loops of another length cannot be with the others. One can play
    /// on top of them.
    fn apart(&mut self, mut tracks: Vec<Track>, from_start: bool) -> Vec<Track> {
        let scope = self.scope;
        let round = |t: &Track| t.again.map(|(_, start)| (start, t.end - start));
        let same = |a: Option<(f64, f64)>, b: Option<(f64, f64)>| match (a, b) {
            (Some(a), Some(b)) => (a.0 - b.0).abs() < 0.001 && (a.1 - b.1).abs() < 0.001,
            _ => a == b,
        };
        // Movements that end are how it looks in the end, so those stay, or a loop with places.
        let main = |tracks: &[Track]| {
            let moving = || tracks.iter().filter(|t| !t.still());
            let ends = moving().find(|t| t.again.is_none());
            ends.or_else(|| moving().find(|t| !t.on_top(scope))).or_else(|| moving().next()).and_then(round)
        };
        if tracks.iter().all(|t| t.still() || same(round(t), main(&tracks))) {
            return tracks;
        }
        let places: Vec<Track> = tracks.iter_mut().map(|t| t.without_place(scope)).collect();
        tracks = places.into_iter().zip(tracks).flat_map(|(place, t)| [place, t]).collect();
        tracks.retain(|t| !t.parts.is_empty());
        let main = main(&tracks);
        let (mut stay, others): (Vec<Track>, Vec<Track>) =
            tracks.into_iter().partition(|t| t.still() || same(round(t), main));
        let top = others.iter().find(|t| t.on_top(scope)).map(round);
        let (top, others): (Vec<Track>, Vec<Track>) =
            others.into_iter().partition(|t| t.on_top(scope) && Some(round(t)) == top);
        let free = from_start && self.beside.is_none() && !self.pictures;
        if free && !top.is_empty() {
            let top = self.together(top, false);
            self.beside = Some(top);
        }
        if !others.is_empty() || !free {
            self.note(BESIDE);
        }
        stay.retain(|t| !t.parts.is_empty());
        stay
    }
}

/// Tokens as they were written, more or less.
fn source(toks: &[Tok]) -> String {
    let mut out = String::new();
    for t in toks {
        match t {
            Tok::Str(s) => out.push_str(&format!("{s:?}")),
            Tok::Num(s) | Tok::Ident(s) | Tok::Op(s) => out.push_str(s),
            Tok::Open(c) | Tok::Close(c) => out.push(*c),
            Tok::Comma => out.push_str(", "),
            Tok::Colon => out.push_str(": "),
        }
    }
    out
}

// Writing steps ------------------------------------------------------------------------------

/// One movement of a step.
#[derive(Clone, Debug, Default)]
struct Move {
    place: Option<String>,
    values: Pose,
    time: f64,
    ease: &'static str,
}

#[derive(Clone, Debug)]
enum Step {
    Pause(f64),
    Moves(Vec<Move>),
}

/// A block as steps.
#[derive(Clone, Debug, Default)]
pub(crate) struct Steps {
    /// The place to write after `at` on the line above.
    pub at: Option<String>,
    /// Steps for a `show` of their own, before the one that repeats.
    pub before: Vec<String>,
    pub lines: Vec<String>,
    /// Steps of a transform that plays on top of them, over and over.
    pub beside: Vec<String>,
    /// The game's transforms that they name, and those whose steps they have.
    pub uses: BTreeSet<String>,
    pub inlined: BTreeSet<String>,
    /// What they change.
    pub changes: BTreeSet<&'static str>,
    pub notes: Vec<String>,
    /// Lines of the block with something in them that was left out.
    pub left_out: Vec<String>,
    /// Whether it turns, and around which point of the picture.
    turns: bool,
    anchor: (f64, f64),
}

/// Something that moves a picture.
pub(crate) enum Source<'a> {
    /// After `at`: a name, a call or `Transform(...)`.
    At(&'a [Tok]),
    Block(&'a [Line]),
}

/// The steps for everything that moves a picture at once.
pub(crate) fn steps(scope: &Scope, sources: &[Source]) -> Steps {
    // The name of a transform says it best.
    if let [Source::At([Tok::Ident(name)])] = sources
        && transform(scope, name).is_some()
    {
        return Steps {
            at: Some(name.clone()),
            uses: BTreeSet::from([name.clone()]),
            changes: scope
                .transforms
                .get(name)
                .map_or_else(BTreeSet::new, |t| steps(scope, &[Source::Block(&t.lines)]).changes),
            ..Default::default()
        };
    }
    let mut player = Player::new(scope, false);
    let vars = Vars::new();
    let mut tracks = Vec::new();
    for s in sources {
        tracks.push(match s {
            Source::Block(lines) => player.block(lines, &vars, false),
            Source::At(toks) => {
                let mut track = Track { times: 1, ..Default::default() };
                player.statement(toks, &vars, &format!("at {}", source(toks)), &mut track);
                track
            }
        });
    }
    let moving = tracks.iter().filter(|t| !t.parts.is_empty()).count();
    let track = if moving == 1 {
        tracks.into_iter().find(|t| !t.parts.is_empty()).unwrap()
    } else {
        player.together(tracks, true)
    };
    let mut out = write(&mut player, track, true);
    if let Some(track) = player.beside.take() {
        let top = write(&mut player, track, false);
        out.turns |= top.turns;
        if top.before.is_empty() {
            out.beside = top.lines;
        } else {
            player.note(BESIDE);
        }
    }
    if out.turns && out.anchor != (0.5, 0.5) {
        player.note(TURNS);
    }
    (out.notes, out.left_out, out.inlined) = (player.notes, player.left_out, player.called);
    out
}

/// A `transform` of the game as one of the story, if it can be one.
pub(crate) fn transform(scope: &Scope, name: &str) -> Option<Steps> {
    scope.named(name)?;
    let mut player = Player::new(scope, false);
    let track = player.call(name, &[], &Vars::new())?;
    if player.beside.is_some() {
        return None;
    }
    let mut out = write(&mut player, track, false);
    if out.turns && out.anchor != (0.5, 0.5) {
        player.note(TURNS);
    }
    (out.notes, out.left_out, out.inlined) = (player.notes, player.left_out, player.called);
    (out.before.is_empty() && !out.lines.is_empty()).then_some(out)
}

/// Writes a track as steps. With `lift`, a place they start from goes to the line above.
fn write(player: &mut Player, mut track: Track, lift: bool) -> Steps {
    let scope = player.scope;
    let mut out = Steps::default();
    let turns = |p: &Part| p.all(scope).get("rotate").and_then(Val::number).is_some_and(|r| r != 0.0);
    out.turns = track.parts.iter().any(turns);
    // What comes before a loop has to be at once: steps repeat all together.
    let mut looped = Vec::new();
    if let Some((first, start)) = track.again {
        if start > 0.0 || track.parts[..first].iter().any(|p| p.time > 0.0) {
            player.note("a loop that comes after other movement plays once");
            track.again = None;
        } else {
            looped = track.parts.split_off(first);
            if looped.is_empty() {
                track.again = None;
            }
        }
    }
    let mut w =
        Writer { scope, state: Values::new(), pose: Pose::new(), steps: Vec::new(), clock: 0.0, cut: false };
    w.play(&track.parts);
    let mut before = std::mem::take(&mut w.steps);
    let mut steps = Vec::new();
    if track.again.is_some() {
        let first: Pose = w.pose.clone();
        w.clock = 0.0;
        w.play(&looped);
        w.wait(track.end);
        steps = std::mem::take(&mut w.steps);
        // The steps before it can be a part of the loop where that changes nothing.
        let set_again: BTreeSet<&str> = match steps.first() {
            Some(Step::Moves(m)) if m[0].time == 0.0 => w.targets(&m[0]).into_keys().collect(),
            _ => BTreeSet::new(),
        };
        let lifted = |k: &str| {
            lift && matches!(&before[..], [Step::Moves(m)] if m[0].place.is_some() && !m[0].values.contains_key(k))
        };
        let same = first.iter().all(|(k, v)| {
            set_again.contains(k)
                || lifted(k) && of_place(k)
                || w.pose.get(k).is_some_and(|n| (n - v).abs() < 1e-6)
        });
        if same {
            before.append(&mut steps);
            steps = std::mem::take(&mut before);
        }
    } else {
        steps.append(&mut before);
        // A counted loop starts over from its first line.
        if track.times > 1 {
            w.wait(track.end);
            steps.append(&mut w.steps);
        }
    }
    let text = |steps: &[Step]| steps.iter().map(line).collect::<Vec<_>>();
    // A place at the very start, unless a loop goes back to it.
    let from_loop = track.again == Some((0, 0.0)) || track.times > 1;
    if lift && !from_loop {
        let first = if before.is_empty() { &mut steps } else { &mut before };
        if let Some(Step::Moves(m)) = first.first_mut()
            && m[0].time == 0.0
            && let Some(place) = m[0].place.take()
        {
            out.at = Some(place);
            if m[0].values.is_empty() {
                first.remove(0);
            }
        }
    }
    (out.before, out.lines) = (text(&before), text(&steps));
    match (track.again, track.times) {
        _ if steps.is_empty() => {}
        (Some(_), _) => out.lines.push("repeat".into()),
        (_, n @ 2..) => out.lines.push(format!("repeat {n}")),
        _ => {}
    }
    let places = before.iter().chain(&steps).flat_map(|s| if let Step::Moves(m) = s { &m[..] } else { &[] });
    let places = places.filter_map(|m| m.place.clone()).chain(out.at.clone());
    out.uses = places.filter(|p| scope.transforms.contains_key(p)).collect();
    out.changes = w.pose.keys().copied().collect();
    let anchor = |k, new| w.pose.get(k).copied().unwrap_or(new);
    out.anchor = (anchor("anchor_x", 0.5), anchor("anchor_y", 1.0));
    if w.cut {
        player.note("movements that overlap were split, which changes their easing a little");
    }
    out
}

/// A line of ATL that puts the values `changed` back to how a new picture has them.
pub(crate) fn reset(changed: &BTreeSet<&'static str>) -> Line {
    let words = START.iter().filter(|(k, _)| changed.contains(k)).map(|(k, v)| {
        let name = match *k {
            "pos_x" => "xpos",
            "pos_y" => "ypos",
            "anchor_x" => "xanchor",
            "anchor_y" => "yanchor",
            "x" => "xoffset",
            "y" => "yoffset",
            "scale_x" => "xzoom",
            "scale_y" => "yzoom",
            "rotation" => "rotate",
            _ => "alpha",
        };
        format!("{name} {v:?}")
    });
    Line { no: 0, indent: 0, text: words.collect::<Vec<_>>().join(" ") }
}

/// Writes parts as steps, one moment after another.
struct Writer<'a> {
    scope: &'a Scope,
    /// Ren'Py's properties so far, and what they are as a pose.
    state: Values,
    pose: Pose,
    steps: Vec<Step>,
    /// When the last step ends.
    clock: f64,
    /// Whether an eased movement had to be split.
    cut: bool,
}

impl Writer<'_> {
    fn wait(&mut self, until: f64) {
        if until - self.clock > 0.001 {
            self.steps.push(Step::Pause(until - self.clock));
            self.clock = until;
        }
    }

    fn play(&mut self, parts: &[Part]) {
        let mut moments: Vec<f64> = parts.iter().map(|p| p.start).collect();
        moments.sort_by(f64::total_cmp);
        moments.dedup_by(|a, b| (*a - *b).abs() < 0.001);
        // Movements that go on past the start of the next ones.
        let mut running: Vec<Move> = Vec::new();
        for (i, &now) in moments.iter().enumerate() {
            let next = moments.get(i + 1).copied().unwrap_or(f64::INFINITY);
            self.wait(now);
            let mut at_once = Move::default();
            for p in parts.iter().filter(|p| (p.start - now).abs() < 0.001) {
                let m = self.convert(p);
                if m.time > 0.0 {
                    running.push(m);
                } else {
                    if m.place.is_some() {
                        at_once.place = m.place;
                        at_once.values.retain(|k, _| !of_place(k));
                    }
                    at_once.values.extend(m.values);
                }
            }
            if at_once.place.is_some() || !at_once.values.is_empty() {
                self.pose.extend(self.targets(&at_once));
                self.steps.push(Step::Moves(vec![at_once]));
            }
            let mut step: Vec<Move> = Vec::new();
            for m in std::mem::take(&mut running) {
                if m.time > next - now + 0.001 {
                    let (first, rest) = self.split(&m, next - now);
                    step.push(first);
                    running.push(rest);
                } else {
                    step.push(m);
                }
            }
            // A value can only be in one movement of a line.
            for i in (1..step.len()).rev() {
                let later = self.targets(&step[i]);
                for m in &mut step[..i] {
                    let mut all = self.targets(m);
                    if all.keys().any(|k| later.contains_key(k)) {
                        all.retain(|k, _| !later.contains_key(k));
                        (m.place, m.values) = (None, all);
                    }
                }
            }
            step.retain(|m| m.place.is_some() || !m.values.is_empty());
            if step.is_empty() {
                continue;
            }
            for m in &step {
                self.pose.extend(self.targets(m));
            }
            self.clock = now + step.iter().map(|m| m.time).fold(0.0, f64::max);
            self.steps.push(Step::Moves(step));
        }
    }

    /// A movement up to `at` seconds, and the rest of it.
    fn split(&mut self, m: &Move, at: f64) -> (Move, Move) {
        let share = at / m.time;
        let half = m.ease == "in_out_sine" && (share - 0.5).abs() < 0.001;
        let done = match m.ease {
            "in_sine" => 1.0 - (share * std::f64::consts::FRAC_PI_2).cos(),
            "out_sine" => (share * std::f64::consts::FRAC_PI_2).sin(),
            "in_out_sine" => (1.0 - (share * std::f64::consts::PI).cos()) / 2.0,
            _ => share,
        };
        self.cut |= m.ease != "linear" && !half;
        let from = |k: &str| {
            let start = START.iter().find(|(n, _)| *n == k).map_or(0.0, |(_, v)| *v);
            self.pose.get(k).copied().unwrap_or(start)
        };
        let values =
            self.targets(m).into_iter().map(|(k, to)| (k, from(k) + (to - from(k)) * done)).collect();
        let (first, second) = if half { ("in_sine", "out_sine") } else { ("linear", "linear") };
        let rest = Move { time: m.time - at, ease: second, ..m.clone() };
        (Move { place: None, values, time: at, ease: first }, rest)
    }

    /// What a movement sets, with the values of its place.
    fn targets(&self, m: &Move) -> Pose {
        let place = m.place.as_ref().and_then(|p| self.scope.place(p)).unwrap_or_default();
        let mut all = self.to_pose(&place);
        all.extend(m.values.clone());
        all
    }

    /// Ren'Py's properties as a pose.
    fn to_pose(&self, state: &Values) -> Pose {
        let mut pose = Pose::new();
        let get = |k: &str| state.get(k).and_then(Val::number);
        for (pos, anchor, offset, zoom, size, names) in [
            ("xpos", "xanchor", "xoffset", "xzoom", self.scope.size.0, ["pos_x", "anchor_x", "x", "scale_x"]),
            ("ypos", "yanchor", "yoffset", "yzoom", self.scope.size.1, ["pos_y", "anchor_y", "y", "scale_y"]),
        ] {
            if let Some(v) = state.get(pos) {
                pose.insert(names[0], v.share(size));
            }
            let scale =
                get("zoom").or(get(zoom)).map(|_| get("zoom").unwrap_or(1.0) * get(zoom).unwrap_or(1.0));
            pose.extend(scale.map(|s| (names[3], s)));
            let mirrored = scale.is_some_and(|s| s < 0.0);
            // Pixels of the picture are moved from its edge.
            let pixels = match state.get(anchor) {
                Some(Val::Int(n)) if *n != 0.0 => {
                    pose.insert(names[1], 0.0);
                    Some(*n)
                }
                Some(v) => {
                    let share = v.number().unwrap_or(0.0);
                    // Mirrored here, a picture turns over at its anchor and not where it is.
                    pose.insert(names[1], if mirrored { 1.0 - share } else { share });
                    None
                }
                None => None,
            };
            if get(offset).is_some() || pixels.is_some() {
                pose.insert(names[2], get(offset).unwrap_or(0.0) - pixels.unwrap_or(0.0));
            }
        }
        pose.extend(get("rotate").map(|v| ("rotation", v)));
        pose.extend(get("alpha").map(|v| ("opacity", v)));
        pose
    }

    /// A part as a movement, from what came before it.
    fn convert(&mut self, p: &Part) -> Move {
        let place = p.place.as_ref().and_then(|p| self.scope.place(p)).unwrap_or_default();
        let mut before = self.to_pose(&self.state);
        before.extend(self.to_pose(&place));
        self.state.extend(place);
        self.state.extend(p.values.clone());
        let after = self.to_pose(&self.state);
        let named = self.to_pose(&p.values);
        let mut values: Pose = after
            .iter()
            .filter(|(k, v)| {
                named.contains_key(*k) || before.get(*k).is_some_and(|b| b != *v) || !before.contains_key(*k)
            })
            .map(|(k, v)| (*k, *v))
            .collect();
        // An offset that came from pixels is gone with them.
        for k in ["x", "y"] {
            if before.contains_key(k) && !after.contains_key(k) {
                values.insert(k, 0.0);
            }
        }
        Move { place: p.place.clone(), values, time: p.time, ease: p.ease }
    }
}

/// A number as a script has it, without noise from dividing pixels.
pub(crate) fn num(v: f64) -> String {
    let v = (v * 100_000.0).round() / 100_000.0;
    format!("{}", if v == 0.0 { 0.0 } else { v })
}

fn line(step: &Step) -> String {
    let moves = match step {
        Step::Pause(time) => return format!("pause {}", num(*time)),
        Step::Moves(moves) => moves,
    };
    let text = |m: &Move| {
        let mut words: Vec<String> = m.place.iter().map(|p| format!("at {p}")).collect();
        for (both, x, y) in [
            ("align_x", "pos_x", "anchor_x"),
            ("align_y", "pos_y", "anchor_y"),
            ("", "x", "y"),
            ("scale", "scale_x", "scale_y"),
            ("", "rotation", "opacity"),
        ] {
            let value = |k: &str| m.values.get(k).map(|v| num(*v));
            match (value(x), value(y)) {
                (Some(a), Some(b)) if a == b && !both.is_empty() => words.push(format!("{both} {a}")),
                (a, b) => words
                    .extend([(x, a), (y, b)].into_iter().filter_map(|(k, v)| Some(format!("{k} {}", v?)))),
            }
        }
        let mut text = words.join(" ");
        if m.time > 0.0 {
            text.push_str(&format!(" over {}", num(m.time)));
            if m.ease != "linear" {
                text.push_str(&format!(" {}", m.ease));
            }
        }
        text
    };
    moves.iter().map(text).collect::<Vec<_>>().join(", ")
}

// Pictures -----------------------------------------------------------------------------------

/// The pictures a block shows one after another.
#[derive(Clone, Debug, Default)]
pub(crate) struct Pictures {
    /// Each with the seconds it shows.
    pub list: Vec<(Picture, f64)>,
    /// Whether they start over.
    pub again: bool,
    /// Whether the first one shows from the start.
    pub at_once: bool,
    pub notes: Vec<String>,
}

pub(crate) fn pictures(scope: &Scope, lines: &[Line]) -> Pictures {
    let mut player = Player::new(scope, true);
    let track = player.block(lines, &Vars::new(), false);
    let track = track.unrolled();
    let at_once = track.parts.first().is_some_and(|p| p.start == 0.0);
    let (first, start) = track.again.filter(|(first, _)| *first < track.parts.len()).unwrap_or((0, 0.0));
    let parts = &track.parts[first..];
    let mut list = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        let end = parts.get(i + 1).map_or(track.end, |n| n.start);
        list.extend(p.picture.clone().map(|picture| (picture, end - p.start)));
    }
    // A loop that starts with a pause starts with its last picture.
    let again = track.again.is_some() && !parts.is_empty();
    if again
        && parts[0].start - start > 0.001
        && let Some((picture, time)) = list.pop()
    {
        list.insert(0, (picture, time + parts[0].start - start));
    }
    Pictures { list, again, at_once, notes: player.notes }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logical_lines;

    fn scope() -> Scope {
        let mut s = Scope { size: (1280.0, 720.0), ..Default::default() };
        s.warpers.insert("soft".into());
        for src in [
            "tworight:\n    xpos 0.7 xanchor 0.5 ypos 1.0 yanchor 1.0 alpha 1.0",
            "hop(high=40, time=0.2):\n    easeout time yoffset -high\n    easein time yoffset 0",
            "bob:\n    linear 1.0 yoffset -10\n    linear 1.0 yoffset 0\n    repeat",
            "drift:\n    xpos 0.0\n    block:\n        linear 1.0 xpos 0.5\n        linear 1.0 xpos 1.0\n        repeat",
            "python:\n    function wobble",
        ] {
            let lines = logical_lines(src);
            s.add_transform(&lines[0].text, &lines[1..], "t.rpy", 1);
        }
        s
    }

    /// The steps of a `show` line's block, with what goes on the line first.
    fn show(at: &[&str], block: &str) -> (String, Vec<String>) {
        let scope = scope();
        let lines = logical_lines(block);
        let at: Vec<Vec<Tok>> = at.iter().map(|a| tokenize(a).unwrap()).collect();
        let mut sources: Vec<Source> = at.iter().map(|a| Source::At(a)).collect();
        if !lines.is_empty() {
            sources.push(Source::Block(&lines));
        }
        let s = steps(&scope, &sources);
        let mut out = vec![format!("at {}", s.at.as_deref().unwrap_or("-"))];
        if !s.before.is_empty() {
            out.extend(s.before);
            out.push("then".into());
        }
        out.extend(s.lines);
        (out.join("\n"), s.notes)
    }

    /// The same, for blocks that lose nothing.
    fn exact(at: &[&str], block: &str) -> String {
        let (steps, notes) = show(at, block);
        assert!(notes.is_empty(), "{block}\n{notes:?}");
        steps
    }

    #[test]
    fn values_and_places_at_once_are_one_line() {
        assert_eq!(exact(&[], "center\nypos 1.1\nalpha 0.0"), "at center\npos_y 1.1 opacity 0");
        assert_eq!(exact(&[], "xalign 0.5 yalign 1.0"), "at -\nalign_x 0.5 align_y 1");
        // Whole numbers are pixels, but an alignment is always a share.
        assert_eq!(exact(&[], "xpos 320 ypos 0.5 xalign 1"), "at -\nalign_x 1 pos_y 0.5");
        assert_eq!(
            exact(&[], "pos (320, 0.5) anchor (0.5, 0)"),
            "at -\npos_x 0.25 anchor_x 0.5 pos_y 0.5 anchor_y 0"
        );
        assert_eq!(exact(&[], "align 0.5, 0.0 offset (10, -4)"), "at -\nalign_x 0.5 align_y 0 x 10 y -4");
        assert_eq!(exact(&[], "xycenter (640, 0.25)"), "at -\nalign_x 0.5 pos_y 0.25 anchor_y 0.5");
        assert_eq!(exact(&["left"], ""), "at left");
        assert_eq!(exact(&["default"], ""), "at center");
        assert_eq!(exact(&["tworight"], "ypos 1.1"), "at tworight\npos_y 1.1");
        assert_eq!(exact(&["left"], "center"), "at center");
        assert_eq!(exact(&["Transform(xalign=0.3, alpha=0.5)"], ""), "at -\nalign_x 0.3 opacity 0.5");
        assert_eq!(exact(&["Position(xpos=0.3, xanchor='center')"], ""), "at -\npos_x 0.3 anchor_x 0.5");
        assert_eq!(exact(&[], "xpos 1280 / 4 + 10 * 2 ypos 9 // 2"), "at -\npos_x 0.26563 pos_y 0.00556");
        assert_eq!(exact(&[], "subpixel True rotate_pad False xpos .5"), "at -\npos_x 0.5");
    }

    #[test]
    fn statements_over_time_are_steps() {
        assert_eq!(
            exact(&["left"], "0.5\neasein 0.5 center alpha 0.0\npause 1\nlinear 2 xpos 0.25 zoom 2.0"),
            "at left\npause 0.5\nat center opacity 0 over 0.5 out_sine\npause 1\npos_x 0.25 scale 2 over 2"
        );
        assert_eq!(
            exact(&[], "ease 1.0 tworight ypos 1.1"),
            "at -\nat tworight pos_y 1.1 over 1 in_out_sine"
        );
        assert_eq!(exact(&[], "warp easeout_cubic 1.0 xpos 0.1"), "at -\npos_x 0.1 over 1 in_cubic");
        assert_eq!(exact(&[], "linear 1.0:\n    xpos 0.1\n    ypos 0.2"), "at -\npos_x 0.1 pos_y 0.2 over 1");
        assert_eq!(exact(&["hop"], ""), "at hop");
        assert_eq!(exact(&["hop(60)"], ""), "at -\ny -60 over 0.2 in_sine\ny 0 over 0.2 out_sine");
        assert_eq!(exact(&["left", "hop(time=1)"], ""), "at left\ny -40 over 1 in_sine\ny 0 over 1 out_sine");
        assert_eq!(exact(&[], "hop"), "at -\ny -40 over 0.2 in_sine\ny 0 over 0.2 out_sine");
        assert_eq!(
            exact(&[], "on show:\n    alpha 0.0\n    linear 1 alpha 1.0"),
            "at -\nopacity 0\nopacity 1 over 1"
        );
    }

    #[test]
    fn parallel_blocks_share_their_lines() {
        assert_eq!(
            exact(
                &[],
                "center\nparallel:\n    ease 1.0 xpos 0.7\nparallel:\n    linear 0.5 alpha 0.0\nalpha 1.0"
            ),
            "at center\npos_x 0.7 over 1 in_out_sine, opacity 0 over 0.5\nopacity 1"
        );
        // One that starts in the middle of another splits it.
        assert_eq!(
            exact(
                &[],
                "xpos 0.0\nparallel:\n    linear 2.0 xpos 1.0\nparallel:\n    0.5\n    linear 1.0 alpha 0.0"
            ),
            "at -\npos_x 0\npos_x 0.25 over 0.5\npos_x 1 over 1.5, opacity 0 over 1"
        );
        assert_eq!(
            exact(&[], "parallel:\n    ease 2.0 yoffset 10\nparallel:\n    1.0\n    linear 1.0 alpha 0.0"),
            "at -\ny 5 over 1 in_sine\ny 10 over 1 out_sine, opacity 0 over 1"
        );
        // Of two that change the same, the later one counts.
        assert_eq!(exact(&["hop"], "yoffset 5"), "at -\ny 5");
        assert_eq!(
            exact(&[], "parallel:\n    linear 1.0 center\nparallel:\n    ease 1.0 xpos 0.1"),
            "at -\nanchor_x 0.5 align_y 1 over 1, pos_x 0.1 over 1 in_out_sine"
        );
    }

    #[test]
    fn loops_repeat() {
        assert_eq!(exact(&["bob"], ""), "at bob");
        assert_eq!(exact(&["left", "bob"], ""), "at left\ny -10 over 1\ny 0 over 1\nrepeat");
        assert_eq!(
            exact(&[], "linear 1 xpos 0.1\n0.5\nrepeat 3"),
            "at -\npos_x 0.1 over 1\npause 0.5\nrepeat 3"
        );
        // A place inside of the loop stays there.
        assert_eq!(
            exact(&[], "offscreenright\nlinear 5 offscreenleft\n1.0\nrepeat"),
            "at -\nat offscreenright\nat offscreenleft over 5\npause 1\nrepeat"
        );
        // What comes before a loop is played again with it if that changes nothing.
        assert_eq!(
            exact(
                &[],
                "center\nalpha 0.5\nblock:\n    linear 1 alpha 1.0\n    linear 1 alpha 0.5\n    repeat"
            ),
            "at center\nopacity 0.5\nopacity 1 over 1\nopacity 0.5 over 1\nrepeat"
        );
        let drift = "at -\npos_x 0\nthen\npos_x 0.5 over 1\npos_x 1 over 1\nrepeat";
        assert_eq!(exact(&["drift"], ""), drift, "no transform of the story can do this");
        // Counted loops inside are written out.
        assert_eq!(
            exact(&[], "block:\n    linear 0.1 xoffset 5\n    linear 0.1 xoffset 0\n    repeat 2\nalpha 0.5"),
            "at -\nx 5 over 0.1\nx 0 over 0.1\nx 5 over 0.1\nx 0 over 0.1\nopacity 0.5"
        );
        let both = "parallel:\n    linear 1 xoffset 5\n    linear 1 xoffset 0\n    repeat\nparallel:\n    ease 2 alpha 0.5\n    repeat";
        assert_eq!(
            exact(&[], both),
            "at -\nx 5 over 1, opacity 0.75 over 1 in_sine\nopacity 0.5 over 1 out_sine, x 0 over 1\nrepeat"
        );
    }

    #[test]
    fn a_loop_of_another_length_plays_on_top() {
        let s = scope();
        let of = |block: &str| {
            let steps = steps(&s, &[Source::Block(&logical_lines(block))]);
            assert_eq!(steps.notes, Vec::<String>::new(), "{block}");
            (steps.lines.join("\n"), steps.beside.join("\n"))
        };
        let turn = "rotation 0\nrotation 360 over 3\nrepeat".to_string();
        let spin = "parallel:\n    align (0.5, 0.5)\n    rotate 0\n    linear 3 rotate 360\n    repeat\n";
        assert_eq!(
            of(&format!("{spin}parallel:\n    linear 1 alpha 0.5")),
            ("align_x 0.5 align_y 0.5\nopacity 0.5 over 1".to_string(), turn.clone())
        );
        // Two loops: the one that goes from place to place is a step.
        assert_eq!(
            of(&format!("{spin}parallel:\n    linear 1 xpos 0.5\n    linear 1 xpos 0.2\n    repeat")
                .replace("align", "yalign")
                .replace("(0.5, 0.5)", "0.5")),
            ("align_y 0.5\npos_x 0.5 over 1\npos_x 0.2 over 1\nrepeat".to_string(), turn)
        );
    }

    #[test]
    fn mirrored_pictures_and_pixel_anchors_stay_in_place() {
        // The left edge of a mirrored picture is the right one of the picture before.
        assert_eq!(exact(&["left"], "xzoom -1.0"), "at left\nanchor_x 1 scale_x -1");
        assert_eq!(exact(&["center"], "xzoom -1.0"), "at center\nscale_x -1");
        assert_eq!(exact(&[], "zoom 0.5 yzoom 2.0"), "at -\nscale_x 0.5 scale_y 1");
        assert_eq!(
            exact(&[], "xanchor 100 xpos 0\nlinear 1 xanchor 0.5"),
            "at -\nalign_x 0 x -100\nanchor_x 0.5 x 0 over 1"
        );
    }

    #[test]
    fn what_is_left_out_is_said() {
        let noted = |block: &str, steps: &str, want: &str| {
            let (got, notes) = show(&[], block);
            assert_eq!(got, steps, "{block}");
            assert!(notes.iter().any(|n| n.contains(want)), "{block}\n{notes:?}");
        };
        noted(
            "xalign 0.5 crop (0, 0, 10, 10) alpha 0.5",
            "at -\nalign_x 0.5 opacity 0.5",
            "`crop` has no counterpart",
        );
        noted("center\nfunction wobble", "at center", "written in Python");
        noted("python", "at -", "written in Python");
        noted("soft 2.0 xpos 0.1", "at -\npos_x 0.1 over 2", "the easing `soft` became `linear`");
        noted("easein_expo 2.0 xpos 0.1", "at -\npos_x 0.1 over 2 out_cubic", "became `out_cubic`");
        noted("xpos somewhere ypos 0.5", "at -\npos_y 0.5", "cannot tell a value of `xpos`");
        noted("linear 1 xpos 0.5 knot 0.2 knot 0.4", "at -\npos_x 0.5 over 1", "curved paths");
        noted("choice:\n    xpos 0.1\nchoice:\n    xpos 0.2", "at -\npos_x 0.1", "the first is taken");
        noted(
            "linear 1 alpha 1.0\nblock:\n    linear 1 yoffset 5\n    linear 1 yoffset 0\n    repeat",
            "at -\nopacity 1 over 1\ny 5 over 1\ny 0 over 1",
            "plays once",
        );
        noted(
            "linear 1 alpha 1.0\nparallel:\n    linear 3 rotate 360\n    repeat\nparallel:\n    linear 1 alpha 0.0",
            "at -\nopacity 1 over 1\nopacity 0 over 1",
            "beside others",
        );
        noted("on hide:\n    linear 1 alpha 0.0", "at -", "`on hide`");
        noted("rotate 45", "at -\nrotation 45", "around its middle");
        assert_eq!(exact(&["truecenter"], "rotate 45"), "at truecenter\nrotation 45");
    }

    #[test]
    fn transforms_become_the_ones_of_the_story() {
        let s = scope();
        let lines = |name: &str| transform(&s, name).map(|t| t.lines.join("\n"));
        assert_eq!(lines("tworight").unwrap(), "pos_x 0.7 anchor_x 0.5 align_y 1 opacity 1");
        assert_eq!(lines("hop").unwrap(), "y -40 over 0.2 in_sine\ny 0 over 0.2 out_sine");
        assert_eq!(lines("bob").unwrap(), "y -10 over 1\ny 0 over 1\nrepeat");
        assert_eq!(lines("drift"), None, "its first line is not in the loop");
        assert_eq!(lines("python"), None);
        assert_eq!(lines("left"), None, "one of Ren'Py's own");
    }

    #[test]
    fn pictures_show_one_after_another() {
        let list = |block: &str| {
            let p = pictures(&scope(), &logical_lines(block));
            let list = p.list.iter().map(|(p, time)| (p.image.clone(), p.with.clone(), num(*time)));
            (list.collect::<Vec<_>>(), p.again, p.at_once)
        };
        let of = |image: &str, with: Option<&str>, time: &str| {
            (image.to_string(), with.map(String::from), time.to_string())
        };
        assert_eq!(
            list("\"a.png\"\npause 2\n\"a b\" with Dissolve(0.5, alpha=True)\n0.15\nrepeat"),
            (vec![of("a.png", None, "2"), of("a b", Some("Dissolve(0.5, alpha=True)"), "0.15")], true, true)
        );
        // The last picture of the loop shows while it pauses first.
        assert_eq!(
            list("\"a\"\nblock:\n    3\n    \"b\" with dissolve\n    1\n    \"a\" with dissolve\n    repeat"),
            (vec![of("a", Some("dissolve"), "3"), of("b", Some("dissolve"), "1")], true, true)
        );
        assert_eq!(
            list("xalign 0.5\nSolid(\"#f00\")\nlinear 1 xalign 1.0"),
            (vec![of("#f00", None, "1")], false, true)
        );
        assert_eq!(list("Transform(\"a.png\", zoom=2)"), (vec![of("a.png", None, "0")], false, true));
        assert_eq!(list("linear 1 xalign 1.0\n\"b\""), (vec![of("b", None, "0")], false, false));
    }
}
