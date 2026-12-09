//! `layeredimage` as the classic-vn template's layered characters: `images/<tag>/base.png`, then
//! a folder per layer in Ren'Py's stacking order (`01_eyes/eyes_open.png`), with a png per look
//! named after the Ren'Py attribute. What Ren'Py decides in Python (`attribute_function`,
//! conditions) is left for a person, and `config.looks` can stand in for it.

use std::collections::{BTreeMap, BTreeSet};

use super::{Line, first_word};
use crate::expr::{self, Tok};

/// An image a layer shows: a Ren'Py image name, or a file.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Img {
    Name(String),
    File(String),
}

impl Img {
    fn from_str(s: &str) -> Img {
        // Ren'Py reads a string with a dot or a slash as a file.
        if s.contains(['.', '/']) { Img::File(s.to_string()) } else { Img::Name(s.to_lowercase()) }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Layer {
    pub name: String,
    /// Always shown (`always`, or the first choice of an `if`): it can be the base.
    pub fixed: bool,
    /// (look, image, whether it is the default).
    pub looks: Vec<(String, Img, bool)>,
    /// An `auto` group: images named `<pattern><x>` are the looks `<prefix>x`.
    pub auto: Option<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Layered {
    pub tag: String,
    pub file: String,
    pub line: usize,
    pub layers: Vec<Layer>,
    /// Attributes without an image (`null`): only `config.looks` can give them layers.
    pub bare: Vec<String>,
    /// A `null` attribute marked `default` (`attribute neutral default null`).
    pub bare_default: Option<String>,
    /// The name `attribute_function` is called with (`Picker(expressions)` gives
    /// `expressions`), when it is one plain name.
    pub function_arg: Option<String>,
    /// What was left out, for the note.
    pub left_out: BTreeSet<String>,
}

/// The lines of `body` at its first indentation, each with the lines indented under it.
fn children(body: &[Line]) -> Vec<(&Line, &[Line])> {
    let Some(base) = body.iter().find(|l| !l.is_comment()).map(|l| l.indent) else { return Vec::new() };
    let mut out = Vec::new();
    let mut k = 0;
    while k < body.len() {
        let l = &body[k];
        let mut end = k + 1;
        while end < body.len() && (body[end].indent > base || body[end].is_comment()) {
            end += 1;
        }
        if !l.is_comment() && l.indent == base {
            out.push((l, &body[k + 1..end]));
        }
        k = end;
    }
    out
}

/// The image a block names: its first string (`always:` followed by `"eileen_base"`).
fn block_image(block: &[Line]) -> Option<Img> {
    let first = block.iter().find(|l| !l.is_comment())?;
    match expr::tokenize(&first.text).ok()?.as_slice() {
        [Tok::Str(s), ..] => Some(Img::from_str(s)),
        _ => None,
    }
}

/// A condition of an `if` layer with the game's starting values: `name`, `not name`,
/// `name == 'text'`, `name != 'text'`, `name is None`, `name is not None`; None for anything else.
fn condition(text: &str, values: &BTreeMap<String, Option<String>>) -> Option<bool> {
    let toks = expr::tokenize(text).ok()?;
    let value = |n: &str| values.get(n).cloned();
    let truthy = |v: &Option<String>| v.as_ref().is_some_and(|s| !s.is_empty());
    Some(match toks.as_slice() {
        [Tok::Ident(n)] => truthy(&value(n)?),
        [Tok::Ident(not), Tok::Ident(n)] if not == "not" => !truthy(&value(n)?),
        [Tok::Ident(n), Tok::Op(op), Tok::Str(s)] if op == "==" => value(n)?.as_deref() == Some(s.as_str()),
        [Tok::Ident(n), Tok::Op(op), Tok::Str(s)] if op == "!=" => value(n)?.as_deref() != Some(s.as_str()),
        [Tok::Ident(n), Tok::Ident(is), Tok::Ident(none)] if is == "is" && none == "None" => {
            value(n)?.is_none()
        }
        [Tok::Ident(n), Tok::Ident(is), Tok::Ident(not), Tok::Ident(none)]
            if is == "is" && not == "not" && none == "None" =>
        {
            value(n)?.is_some()
        }
        _ => return None,
    })
}

/// `layeredimage TAG:` and its block.
/// `values` are the game's `default`/`define` strings (None for `None`), for `if` layers.
pub(crate) fn parse(
    tag: &str,
    file: &str,
    line: usize,
    body: &[Line],
    values: &BTreeMap<String, Option<String>>,
) -> Layered {
    let mut li = Layered { tag: tag.to_string(), file: file.to_string(), line, ..Default::default() };
    let items = children(body);
    let mut k = 0;
    while k < items.len() {
        let (l, block) = items[k];
        k += 1;
        let text = l.text.trim_end_matches(':').trim();
        let (kw, rest) = first_word(text);
        match kw {
            "always" => {
                let img = match expr::tokenize(rest).ok().as_deref() {
                    Some([Tok::Str(s), ..]) => Some(Img::from_str(s)),
                    _ => block_image(block),
                };
                match img {
                    Some(img) => li.layers.push(Layer {
                        name: "always".into(),
                        fixed: true,
                        looks: vec![("default".into(), img, true)],
                        auto: None,
                    }),
                    None => {
                        li.left_out.insert("an `always` layer that is not a plain image".into());
                    }
                }
            }
            "if" => {
                // `if` / `elif` / `else`: the choice that holds for the game's starting values stands
                // (the first one when a condition is more than `name == 'text'`).
                let mut branches = vec![(Some(rest), block)];
                while k < items.len() && ["elif", "else"].contains(&first_word(&items[k].0.text).0) {
                    let (kw, cond) = first_word(items[k].0.text.trim_end_matches(':').trim());
                    branches.push(((kw == "elif").then_some(cond), items[k].1));
                    k += 1;
                }
                // Some(None): no choice holds, so the layer shows nothing.
                let mut chosen = Some(None);
                for (cond, b) in &branches {
                    match cond.map_or(Some(true), |c| condition(c, values)) {
                        Some(true) => {
                            chosen = Some(Some(*b));
                            break;
                        }
                        Some(false) => {}
                        None => {
                            chosen = None;
                            break;
                        }
                    }
                }
                let block = match chosen {
                    Some(b) => b,
                    None => {
                        li.left_out.insert("`if` layers (the import shows their first choice)".into());
                        Some(block)
                    }
                };
                if let Some(img) = block.and_then(block_image) {
                    li.layers.push(Layer {
                        name: "if".into(),
                        fixed: true,
                        looks: vec![("default".into(), img, true)],
                        auto: None,
                    });
                }
            }
            "group" => li.group(rest, block),
            "attribute" => {
                if let Some(look) = li.attribute(rest, block, None, None, None) {
                    li.layers.push(Layer { name: look.0.clone(), looks: vec![look], ..Default::default() });
                }
            }
            "attribute_function" => {
                // `F(name)`: the import reads `name` if it is a list of looks (see `lay_out`).
                li.function_arg = match expr::tokenize(rest).ok().as_deref() {
                    Some([Tok::Ident(_), Tok::Open('('), Tok::Ident(arg), Tok::Close(')')]) => {
                        Some(arg.clone())
                    }
                    _ => None,
                };
                li.left_out.insert("`attribute_function` (Python)".into());
            }
            other => {
                li.left_out.insert(format!("`{other}`"));
            }
        }
    }
    li
}

impl Layered {
    /// `group NAME [auto] [multiple] [prefix P] [variant V]` and its attributes.
    fn group(&mut self, header: &str, block: &[Line]) {
        let words: Vec<&str> = header.split_whitespace().collect();
        let Some(&name) = words.first() else { return };
        let (mut auto, mut multiple, mut prefix, mut variant) = (false, false, None, None);
        let mut w = 1;
        while w < words.len() {
            match words[w] {
                "auto" => auto = true,
                "multiple" => multiple = true,
                "prefix" => {
                    prefix = words.get(w + 1).map(|s| s.trim_matches(['"', '\x27']).to_string());
                    w += 1;
                }
                "variant" => {
                    variant = words.get(w + 1).map(|s| s.trim_matches(['"', '\x27']).to_string());
                    w += 1;
                }
                other => {
                    self.left_out.insert(format!("group property `{other}`"));
                }
            }
            w += 1;
        }
        let mut layer = Layer { name: name.to_string(), ..Default::default() };
        for (l, sub) in children(block) {
            let text = l.text.trim_end_matches(':').trim();
            let (kw, rest) = first_word(text);
            if kw != "attribute" {
                self.left_out.insert(format!("`{kw}` in a group"));
                continue;
            }
            let group = (!multiple).then_some(name);
            if let Some(look) = self.attribute(rest, sub, group, variant.as_deref(), prefix.as_deref()) {
                if multiple {
                    // Looks of a `multiple` group can show together: a layer each.
                    self.layers.push(Layer { name: look.0.clone(), looks: vec![look], ..Default::default() });
                } else {
                    layer.looks.push(look);
                }
            }
        }
        if auto {
            let variant = variant.map(|v| format!("{v}_")).unwrap_or_default();
            let pattern = format!("{}_{name}_{variant}", self.tag.replace(' ', "_"));
            let prefix = prefix.map(|p| format!("{p}_")).unwrap_or_default();
            layer.auto = Some((pattern.to_lowercase(), prefix));
        }
        if !layer.looks.is_empty() || layer.auto.is_some() {
            self.layers.push(layer);
        }
    }

    /// `attribute NAME [default] [IMAGE | null]`: (look, image, default), or None for `null`.
    fn attribute(
        &mut self,
        rest: &str,
        block: &[Line],
        group: Option<&str>,
        variant: Option<&str>,
        prefix: Option<&str>,
    ) -> Option<(String, Img, bool)> {
        let (raw, after) = first_word(rest);
        if raw.is_empty() {
            return None;
        }
        let look = match prefix {
            Some(p) => format!("{p}_{raw}"),
            None => raw.to_string(),
        };
        let (mut default, mut null, mut img) = (false, false, None);
        for t in expr::tokenize(after).unwrap_or_default() {
            match t {
                Tok::Ident(w) if w == "default" => default = true,
                Tok::Ident(w) if w == "null" => null = true,
                Tok::Str(s) if img.is_none() => img = Some(Img::from_str(&s)),
                Tok::Ident(w) if ["if_any", "if_all", "if_not"].contains(&w.as_str()) => {
                    self.left_out.insert("attribute conditions (`if_any`, `if_all`, `if_not`)".into());
                }
                _ => {}
            }
        }
        if null {
            if default && self.bare_default.is_none() {
                self.bare_default = Some(look.clone());
            }
            self.bare.push(look);
            return None;
        }
        // Without an image, Ren'Py names it <tag>_<group>_<variant>_<attribute>.
        let img = img.or_else(|| block_image(block)).unwrap_or_else(|| {
            let parts: Vec<&str> =
                [Some(self.tag.as_str()), group, variant, Some(raw)].into_iter().flatten().collect();
            Img::Name(parts.join("_").replace(' ', "_").to_lowercase())
        });
        Some((look, img, default))
    }
}
