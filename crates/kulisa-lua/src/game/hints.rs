//! Tells the developer about mistakes that stop nothing: options, widget properties and settings
//! that the engine ignores, broken `{tags}` in the story, and steps that nothing plays. Only
//! development runs look for them, so they never bother a player.

use std::collections::{BTreeMap, HashSet};

use kulisa_platform::{CONFIG_FILE, ConfigValue, SETTINGS};
use kulisa_story::{Diagnostics, Event, Program, suggest};
use mlua::{Lua, Table, Value as LuaValue};

use super::{PRELUDE_NAME, State};

const NOTHING_MOVES: &str = "https://nikolchaa.github.io/Kulisa/story/movement/#when-nothing-moves";

impl State {
    /// Tells about a mistake in the line of the game that runs now.
    pub fn hint(&mut self, message: &str) {
        let places = self.lua.try_upgrade().map(|lua| places(&lua)).unwrap_or_default();
        let here = places.first().map_or_else(String::new, |p| format!("{p}: "));
        // The mistake may be in what the caller passed to a helper.
        let from = places.get(1).map_or_else(String::new, |p| format!(" (called from {p})"));
        self.tell(format!("{here}{message}"), &from);
    }

    /// Tells about a mistake, once wherever it came `from`: in the log, and on screen in
    /// development runs. The game's `error` handlers do not get it.
    fn tell(&mut self, message: String, from: &str) {
        let shown = format!("{message}{from}");
        if self.errors.hinted.insert(message) {
            log::warn!("{shown}");
            if self.errors.dev {
                self.errors.push(&shown);
            }
        }
    }
}

/// The line of the game's own Luau that runs now, like `main.luau:12`, and the one that called its
/// function.
fn places(lua: &Lua) -> Vec<String> {
    let frames = (0..).map_while(|level| {
        lua.inspect_stack(level, |d| {
            let source = d.source().short_src.unwrap_or_default().into_owned();
            // Functions of the engine have no line.
            let line = d.current_line().filter(|_| source != PRELUDE_NAME)?;
            // One line of a story has its line in the name already (see `Chunk::name`).
            let story_line = source.rsplit_once(':').is_some_and(|(_, n)| n.parse::<usize>().is_ok());
            Some(if story_line { source } else { format!("{source}:{line}") })
        })
    });
    frames.skip_while(Option::is_none).map_while(|frame| frame).take(2).collect()
}

/// The names in `t` that are not `known`, in development runs. The ones that start with `_` are
/// the game's own.
pub(crate) fn unknown(st: &State, t: &Table, known: impl Fn(&str) -> bool) -> Vec<String> {
    if !st.errors.dev {
        return Vec::new();
    }
    let mut names: Vec<String> = t
        .pairs::<LuaValue, LuaValue>()
        .flatten()
        .filter_map(|(key, _)| key.as_string().map(|s| s.to_string_lossy()))
        .filter(|name| !name.starts_with('_') && !known(name))
        .collect();
    names.sort();
    names
}

/// Tells about every name in `t` that is not one of the options `what` takes.
pub(crate) fn options<'a>(st: &mut State, what: &str, t: impl Into<Option<&'a Table>>, known: &[&str]) {
    let Some(t) = t.into() else { return };
    for name in unknown(st, t, |n| known.contains(&n)) {
        let help = match suggest(&name, known.iter().copied()) {
            Some(meant) => format!("; did you mean `{meant}`?"),
            None if known.len() > 16 => String::new(),
            None => format!("; it takes {}", known.join(", ")),
        };
        st.hint(&format!("{what} has no option `{name}`{help}"));
    }
}

/// Tells about settings in `kulisa.toml` that look like misspelled ones. Others may be the game's
/// own, which its scripts read from `kulisa.config`.
pub(crate) fn settings(st: &mut State) {
    if !st.errors.dev {
        return;
    }
    let raw = st.config.raw.clone();
    let mut check = |names: &BTreeMap<String, ConfigValue>, prefix: &str, known: &[&str]| {
        for name in names.keys().filter(|n| !known.contains(&n.as_str())) {
            if let Some(meant) = suggest(name, known.iter().copied()) {
                let message =
                    format!("{CONFIG_FILE}: nothing reads `{prefix}{name}`; did you mean `{prefix}{meant}`?");
                st.tell(message, "");
            }
        }
    };
    let sections: Vec<&str> = SETTINGS.iter().map(|(s, _)| *s).filter(|s| !s.contains('.')).collect();
    check(&raw.root, "", &sections);
    for (section, known) in SETTINGS {
        if let Some(ConfigValue::Table(names)) = raw.get(section) {
            check(names, &format!("{section}."), known);
        }
    }
}

/// The sources of the game's Luau files.
fn scripts(st: &State) -> impl Iterator<Item = String> {
    let files = st.assets.list("").into_iter().filter(|f| f.ends_with(".luau"));
    files.filter_map(|f| st.assets.read_string(&f).ok())
}

/// Tells about mistakes in the `{tags}` of a story before their lines show.
pub(crate) fn tags(st: &mut State, story: &Program) {
    if !st.errors.dev {
        return;
    }
    let scripts: Vec<String> = scripts(st).collect();
    let scripts: Vec<&str> = scripts.iter().map(String::as_str).collect();
    let errors = Diagnostics(story.tag_errors(Some(&scripts)));
    if !errors.0.is_empty() {
        let errors = errors.with_lines(|file| st.assets.read_string(file).ok());
        st.tell(errors.to_string(), "");
    }
}

/// Remembers the texts with broken tags in what the story shows now, so that [`text`] can name
/// their line. It is no mistake yet: a script may take tags of its own out of them.
pub(crate) fn said(st: &mut State, now: Option<&Event>) {
    if !st.errors.dev {
        return;
    }
    let texts: Vec<&String> = match now {
        Some(Event::Say(line) | Event::Input { prompt: line, .. }) => vec![&line.text],
        Some(Event::Menu { caption, items }) => {
            caption.iter().map(|c| &c.text).chain(items.iter().map(|i| &i.text)).collect()
        }
        _ => Vec::new(),
    };
    let place = st.story.as_ref().and_then(|s| s.vm.position_loc());
    let place = place.map(|loc| format!("{}:{}:", loc.file, loc.line));
    let broken = texts.into_iter().filter(|t| kulisa_text::parse(t).is_err());
    st.errors.said = broken.filter_map(|t| Some((t.clone(), place.clone()?))).collect();
}

/// Tells about a broken tag in a text that shows, unless its line has one that [`tags`] told about.
/// `here`: the line that runs now made the text.
pub(crate) fn text(st: &mut State, text: &str, here: bool) {
    let Err(e) = kulisa_text::parse(text) else { return };
    let said = st.errors.said.iter().find(|(said, _)| text.contains(said.as_str()));
    let place = said.map(|(_, place)| place.clone());
    let told = |what: &str| st.errors.hinted.iter().any(|told| told.contains(what));
    if told(text) || place.as_deref().is_some_and(told) {
        return;
    }
    let message = format!("{}, in the text \"{text}\"", e.message);
    match place {
        Some(place) => st.tell(format!("{place} {message}"), ""),
        None if here => st.hint(&message),
        None => st.tell(message, ""),
    }
}

/// The fields that the game's scripts read: from a line's character (`who.color`), and from
/// anything (`x.color` or `"color"`).
#[derive(Default)]
pub(crate) struct Scripts {
    who: Vec<String>,
    any: HashSet<String>,
}

impl Scripts {
    fn read(st: &State) -> Scripts {
        let mut out = Scripts::default();
        for src in scripts(st) {
            // Pieces are a word with what ends it, like `who.`.
            let mut before = "";
            for piece in src.split_inclusive(|c: char| !c.is_alphanumeric() && c != '_') {
                let word = piece.trim_end_matches(|c: char| !c.is_alphanumeric() && c != '_');
                if before == "who." {
                    out.who.push(word.to_string());
                }
                if before.ends_with(['.', '"', '\'']) {
                    out.any.insert(word.to_string());
                }
                before = piece;
            }
        }
        out
    }
}

/// Tells when the story moves things and no script of the game plays that, as in games made before
/// stories could.
pub(crate) fn steps(st: &mut State, story: &Program) {
    let Some(loc) = story.first_steps().filter(|_| st.errors.dev) else { return };
    let scripts = st.scripts.take().unwrap_or_else(|| Scripts::read(st));
    if !scripts.any.contains("moves") {
        let (file, line) = (&loc.file, loc.line);
        st.tell(format!("{file}:{line}: the scripts of this game play no steps; see {NOTHING_MOVES}"), "");
    }
    st.scripts = Some(scripts);
}

/// Tells about options of a story's `Character(name, options)` that look like misspelled ones.
/// Others may be there for the game's own use, so only a name that no script reads, and that is
/// close to one they do, counts.
pub(crate) fn character(st: &mut State, options: &Table) {
    let names = unknown(st, options, |_| false);
    if names.is_empty() {
        return;
    }
    let scripts = st.scripts.take().unwrap_or_else(|| Scripts::read(st));
    for name in names.iter().filter(|n| !scripts.any.contains(*n)) {
        // `name` and `id` are there without being options.
        let read = scripts.who.iter().map(String::as_str).filter(|w| !["name", "id"].contains(w));
        // The engine itself reads `image`, for `kitty happy "..."`.
        if let Some(meant) = suggest(name, read.chain(["image"])) {
            st.hint(&format!("nothing reads the option `{name}`; did you mean `{meant}`?"));
        }
    }
    st.scripts = Some(scripts);
}
