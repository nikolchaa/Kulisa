//! The look of a game's in-game screens as the template's `game/theme.luau`: the text box,
//! names, dialogue and choices from the styles Ren'Py's screens use (`gui.*` defines
//! included), the quick menu's buttons from `screen quick_menu`, and the click-to-continue
//! mark from `screen ctc`. Images and fonts they use come along.

use std::collections::BTreeSet;

use crate::Note;
use crate::expr::quote;
use crate::menu::{Defs, Look, Value};

pub(crate) struct Theme {
    /// `theme.<part> = { ... }` lines for game/theme.luau.
    pub lines: Vec<String>,
    /// Files to copy: (path in the Ren'Py game folder, path in the new game).
    pub files: Vec<(String, String)>,
    pub notes: Vec<Note>,
}

/// Where the theme's images go in the new game, apart from the template's own gui/.
const IMAGES: &str = "gui/renpy";

struct Out<'a> {
    defs: &'a Defs,
    files: Vec<(String, String)>,
    notes: Vec<Note>,
    icons: Option<Icons>,
}

/// An icon font used through a custom text tag (`{icon=name}`): the tag's name, the font file
/// and the characters by name.
struct Icons {
    tag: String,
    font: String,
    chars: Vec<(String, char)>,
}

fn num(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Int(n) => Some(*n as f64),
        Value::Float(f) => Some(*f),
        _ => None,
    }
}

fn int(v: Option<&Value>) -> Option<i64> {
    num(v).map(|n| n.round() as i64)
}

fn string(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::Str(s) => Some(s.clone()),
        _ => None,
    }
}

/// `{ top, right, bottom, left }` from a look's padding.
fn padding(look: &Look) -> Option<String> {
    let side = |s: &str| int(look.idle.get(&format!("{s}_padding")));
    let [l, t, r, b] = [side("left"), side("top"), side("right"), side("bottom")];
    if [l, t, r, b].iter().all(Option::is_none) {
        return None;
    }
    let (l, t, r, b) = (l.unwrap_or(0), t.unwrap_or(0), r.unwrap_or(0), b.unwrap_or(0));
    Some(format!("{{ {t}, {r}, {b}, {l} }}"))
}

fn slice(s: &[i64; 4]) -> Option<String> {
    (s.iter().any(|v| *v != 0)).then(|| format!("{{ {}, {}, {}, {} }}", s[0], s[1], s[2], s[3]))
}

/// A Luau string with `\u{...}` escapes for characters outside ASCII printables.
fn luau_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (' '..='~').contains(&c) => out.push(c),
            c => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
        }
    }
    out.push('"');
    out
}

fn table(fields: &[(&str, Option<String>)]) -> Option<String> {
    let set: Vec<String> =
        fields.iter().filter_map(|(k, v)| v.as_ref().map(|v| format!("{k} = {v}"))).collect();
    (!set.is_empty()).then(|| format!("{{ {} }}", set.join(", ")))
}

fn number(n: f64) -> String {
    if n.fract() == 0.0 { format!("{}", n as i64) } else { format!("{n}") }
}

impl Out<'_> {
    /// A file of the game, copied: its path in the new game, quoted.
    fn file(&mut self, path: &str, to_folder: &str) -> Option<String> {
        let from =
            [path.to_string(), format!("images/{path}")].into_iter().find(|p| self.defs.files.contains(p))?;
        let name = path.trim_start_matches("gui/");
        let to = if to_folder == "fonts" {
            format!("fonts/{}", name.rsplit('/').next().unwrap_or(name))
        } else {
            format!("{to_folder}/{name}")
        };
        if !self.files.iter().any(|(_, t)| *t == to) {
            self.files.push((from, to.clone()));
        }
        Some(quote(&to))
    }

    fn font(&mut self, v: Option<&Value>) -> Option<String> {
        let f = string(v)?;
        self.file(&f, "fonts")
    }

    fn color(v: Option<&Value>) -> Option<String> {
        string(v).filter(|c| c.starts_with('#')).map(|c| quote(&c))
    }

    /// A background: an image (with its slice) or a color.
    fn background(&mut self, v: Option<&Value>) -> (Option<String>, Option<String>, Option<String>) {
        match v {
            Some(Value::Str(p)) => (self.file(p, IMAGES), None, None),
            Some(Value::Frame { image, slice: s }) => (self.file(image, IMAGES), slice(s), None),
            Some(Value::Solid(c)) => (None, None, Some(quote(c))),
            _ => (None, None, None),
        }
    }

    /// Text in a label: icon tags become the icon's character (returned apart), the rest stays.
    fn label(&self, text: &str) -> (String, Option<char>) {
        let mut icon = None;
        let mut rest = text.to_string();
        if let Some(icons) = &self.icons {
            let open = format!("{{{}=", icons.tag);
            while let Some(p) = rest.find(&open) {
                let Some(end) = rest[p..].find('}') else { break };
                let name = rest[p + open.len()..p + end].to_string();
                icon = icon.or_else(|| icons.chars.iter().find(|(n, _)| *n == name).map(|(_, c)| *c));
                rest.replace_range(p..p + end + 1, "");
            }
        }
        (rest.trim().to_string(), icon)
    }

    fn textbox(&mut self) -> Option<String> {
        let window = self.defs.look("window");
        let (image, slice, color) = self.background(window.idle.get("background"));
        table(&[
            ("image", image),
            ("color", color),
            ("slice", slice),
            ("height", int(window.idle.get("ysize")).map(|v| v.to_string())),
        ])
    }

    fn name(&mut self) -> Option<String> {
        let namebox = self.defs.look("namebox");
        let label = self.defs.look("say_label");
        let (image, slice, color) = self.background(namebox.idle.get("background"));
        let box_ =
            table(&[("image", image), ("color", color), ("slice", slice), ("padding", padding(&namebox))]);
        table(&[
            ("x", num(namebox.idle.get("xpos")).map(number)),
            ("y", num(namebox.idle.get("ypos")).map(number)),
            ("font", self.font(label.idle.get("font"))),
            ("size", int(label.idle.get("size")).map(|v| v.to_string())),
            ("color", Self::color(label.idle.get("color"))),
            ("box", box_),
        ])
    }

    fn dialogue(&mut self) -> Option<String> {
        let d = self.defs.look("say_dialogue");
        table(&[
            ("x", num(d.idle.get("xpos")).map(number)),
            ("y", num(d.idle.get("ypos")).map(number)),
            ("width", num(d.idle.get("xsize")).map(number)),
            ("font", self.font(d.idle.get("font"))),
            ("size", int(d.idle.get("size")).map(|v| v.to_string())),
            ("color", Self::color(d.idle.get("color"))),
            // Ren'Py sets lines at the font's own spacing.
            ("line_height", d.idle.contains_key("xpos").then(|| "1.2".to_string())),
        ])
    }

    fn choice(&mut self) -> Option<String> {
        let vbox = self.defs.look("choice_vbox");
        let button = self.defs.look("choice_button");
        let text = self.defs.look("choice_button_text");
        let (idle, idle_slice, fill) = self.background(button.idle.get("background"));
        let (hover, _, hover_fill) = self.background(button.hover.get("background"));
        if idle.is_none() && fill.is_none() {
            return None;
        }
        table(&[
            ("y", num(vbox.idle.get("ypos")).filter(|y| *y > 1.0).map(number)),
            ("spacing", int(vbox.idle.get("spacing")).map(|v| v.to_string())),
            ("width", int(button.idle.get("xsize")).map(|v| v.to_string())),
            ("idle", idle),
            ("hover", hover),
            ("fill", fill),
            ("hover_fill", hover_fill),
            ("slice", idle_slice),
            ("padding", padding(&button)),
            ("font", self.font(text.idle.get("font"))),
            ("size", int(text.idle.get("size")).map(|v| v.to_string())),
            ("color", Self::color(text.idle.get("color"))),
            ("hover_color", Self::color(text.hover.get("color"))),
        ])
    }

    /// `screen quick_menu`: its text buttons with the actions the template knows, and where
    /// its row is aligned.
    fn quick(&mut self) -> Option<String> {
        let screen = self.defs.screens.get("quick_menu")?;
        let mut items = Vec::new();
        let (mut x, mut y, mut spacing) = (None, None, None);
        for l in &screen.body {
            let t = l.text.trim_end_matches(':').trim();
            if let Some(v) = t.strip_prefix("xalign ") {
                x = v.trim().parse::<f64>().ok();
            } else if let Some(v) = t.strip_prefix("yalign ") {
                y = v.trim().parse::<f64>().ok();
            } else if let Some(v) = t.strip_prefix("spacing ") {
                spacing = v.trim().parse::<f64>().ok();
            }
            let Some(rest) = t.strip_prefix("textbutton ") else { continue };
            let Some((label, action)) = rest.split_once(" action ") else { continue };
            let Some(Value::Str(label)) = self.defs.eval(label.trim()) else { continue };
            let action = action.split(" alternate ").next().unwrap_or(action).trim();
            let Some(action) = quick_action(action) else {
                self.notes.push(Note {
                    file: screen.file.clone(),
                    line: l.no,
                    message: format!("quick menu button `{label}`: its action `{action}` is not converted"),
                });
                continue;
            };
            let (label, icon) = self.label(&label);
            let icon = icon.map(|c| format!(", icon = {}", luau_str(&c.to_string()))).unwrap_or_default();
            items.push(format!("{{ label = {}, action = {}{icon} }}", luau_str(&label), quote(action)));
        }
        if items.is_empty() {
            return None;
        }
        let button = self.defs.look("quick_button");
        let text = self.defs.look("quick_button_text");
        let (idle, slice, _) = self.background(button.idle.get("background"));
        let (hover, _, _) = self.background(button.hover.get("background"));
        let icon_font = self.icons.as_ref().map(|i| i.font.clone());
        let insensitive =
            ["quick_button_text_insensitive_color", "button_text_insensitive_color", "insensitive_color"]
                .iter()
                .find_map(|n| self.defs.gui(n));
        let icon_font = icon_font.and_then(|f| self.file(&f, "fonts"));
        table(&[
            ("items", Some(format!("{{ {} }}", items.join(", ")))),
            ("x", x.map(number)),
            ("y", y.map(number)),
            ("spacing", spacing.map(number)),
            ("font", self.font(text.idle.get("font"))),
            ("icon_font", icon_font),
            ("size", int(text.idle.get("size")).map(|v| v.to_string())),
            ("color", Self::color(text.idle.get("color"))),
            ("hover_color", Self::color(text.hover.get("color"))),
            ("selected_color", Self::color(self.defs.gui("quick_button_text_selected_color").as_ref())),
            ("disabled_color", Self::color(insensitive.as_ref())),
            ("idle", idle),
            ("hover", hover),
            ("slice", slice),
            ("padding", padding(&button)),
        ])
    }

    /// `screen ctc`: Ren'Py shows it while a line waits for a click. Its texts (an icon, a
    /// label) and where they are aligned.
    fn ctc(&mut self) -> Option<String> {
        let screen = self.defs.screens.get("ctc")?;
        let (mut x, mut y, mut gap) = (None, None, None);
        let mut texts: Vec<CtcText> = Vec::new();
        let mut current: Option<usize> = None;
        let mut text_indent = 0;
        for l in &screen.body {
            let t = l.text.trim_end_matches(':').trim();
            if current.is_some() && l.indent <= text_indent {
                current = None;
            }
            if let Some(rest) = t.strip_prefix("text ") {
                let lit = rest.split(" at ").next().unwrap_or(rest).trim();
                if let Some(Value::Str(s)) = self.defs.eval(lit) {
                    texts.push(CtcText { text: s, ..Default::default() });
                    current = Some(texts.len() - 1);
                    text_indent = l.indent;
                }
                continue;
            }
            let (key, value) = t.split_once(' ').unwrap_or((t, ""));
            match (current, key) {
                (Some(i), "size") => texts[i].size = self.defs.eval(value).and_then(|v| int(Some(&v))),
                (Some(i), "color") => texts[i].color = self.defs.eval(value),
                (Some(i), "font") => texts[i].font = self.defs.eval(value),
                (None, "xalign") => x = value.trim().parse::<f64>().ok(),
                (None, "yalign") => y = value.trim().parse::<f64>().ok(),
                (None, "spacing") => gap = value.trim().parse::<f64>().ok(),
                _ => {}
            }
        }
        let mut icon = None;
        let mut label = None;
        for t in &texts {
            let (rest, c) = self.label(&t.text);
            if let Some(c) = c.filter(|_| icon.is_none()) {
                icon = Some((c, t.size, t.color.clone()));
            }
            if !rest.is_empty() && label.is_none() {
                label = Some((rest, t.size, t.color.clone(), t.font.clone()));
            }
        }
        if icon.is_none() && label.is_none() {
            return None;
        }
        let color =
            label.as_ref().and_then(|l| l.2.clone()).or_else(|| icon.as_ref().and_then(|i| i.2.clone()));
        let icon_font = self.icons.as_ref().map(|i| i.font.clone());
        let icon_font = icon.as_ref().and(icon_font).and_then(|f| self.file(&f, "fonts"));
        let font = label.as_ref().and_then(|l| l.3.clone());
        table(&[
            ("text", label.as_ref().map(|l| luau_str(&l.0))),
            ("font", self.font(font.as_ref())),
            ("size", label.as_ref().and_then(|l| l.1).map(|v| v.to_string())),
            ("color", Self::color(color.as_ref())),
            ("icon", icon.as_ref().map(|i| luau_str(&i.0.to_string()))),
            ("icon_font", icon_font),
            ("icon_size", icon.as_ref().and_then(|i| i.1).map(|v| v.to_string())),
            ("x", x.map(number)),
            ("y", y.map(number)),
            ("gap", gap.map(number)),
        ])
    }
}

/// A `text` of a ctc screen and its properties.
#[derive(Default)]
struct CtcText {
    text: String,
    size: Option<i64>,
    color: Option<Value>,
    font: Option<Value>,
}

/// The template's quick-menu action for a Ren'Py action.
fn quick_action(action: &str) -> Option<&'static str> {
    let compact: String = action.chars().filter(|c| !c.is_whitespace()).collect();
    let compact = compact.replace('"', "'");
    Some(match compact.as_str() {
        "Rollback()" => "back",
        "ShowMenu('history')" => "history",
        "Skip()" => "skip",
        "Preference('auto-forward','toggle')" => "auto",
        "ShowMenu('save')" => "save",
        "ShowMenu('load')" => "load",
        "QuickSave()" => "quick_save",
        "QuickLoad()" => "quick_load",
        "ShowMenu('preferences')" => "prefs",
        "ShowMenu()" => "menu",
        "HideInterface()" => "hide",
        _ => return None,
    })
}

/// A self-closing custom text tag that draws icons from a font: the file that registers it
/// (`config.self_closing_custom_text_tags["icon"] = ...`) also holds a font file and a dict of
/// names to single characters (`'icon-book': u''`).
fn icons(sources: &[(String, String)]) -> Option<Icons> {
    for (_, src) in sources {
        let Some(at) = src.find("config.self_closing_custom_text_tags[") else { continue };
        let rest = &src[at + "config.self_closing_custom_text_tags[".len()..];
        let tag: String = rest
            .trim_start_matches(['"', '\''])
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        let font = src
            .split(['"', '\''])
            .find(|s| [".ttf", ".otf"].iter().any(|e| s.to_lowercase().ends_with(e)) && !s.contains(' '));
        let Some(font) = font.map(str::to_string) else { continue };
        let mut chars = Vec::new();
        for line in src.lines() {
            let line = line.trim().trim_end_matches(',');
            let Some((name, value)) = line.split_once(':') else { continue };
            let name = name.trim().trim_matches(['"', '\'']);
            let value = value.trim().trim_start_matches('u').trim_matches(['"', '\'']);
            let Some(hex) = value.strip_prefix("\\u") else { continue };
            if let Some(c) = u32::from_str_radix(hex, 16).ok().and_then(char::from_u32) {
                chars.push((name.to_string(), c));
            }
        }
        if !tag.is_empty() && !chars.is_empty() {
            return Some(Icons { tag, font, chars });
        }
    }
    None
}

/// The theme of the game whose scripts are `sources`.
pub(crate) fn theme(sources: &[(String, String)], files: &BTreeSet<String>) -> Theme {
    let defs = Defs::read(sources, files);
    let mut out = Out { defs: &defs, files: Vec::new(), notes: Vec::new(), icons: icons(sources) };
    let mut lines = Vec::new();
    // Only games that place their dialogue themselves (Ren'Py's gui.rpy does) get a theme.
    if out.defs.look("say_dialogue").idle.contains_key("xpos") {
        for (part, value) in [
            ("textbox", out.textbox()),
            ("name", out.name()),
            ("dialogue", out.dialogue()),
            ("choice", out.choice()),
        ] {
            if let Some(v) = value {
                lines.push(format!("theme.{part} = {v}"));
            }
        }
    }
    if let Some(v) = out.quick() {
        lines.push(format!("theme.quick = {v}"));
    }
    if let Some(v) = out.ctc() {
        lines.push(format!("theme.ctc = {v}"));
    }
    Theme { lines, files: out.files, notes: out.notes }
}
