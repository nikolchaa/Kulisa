//! Ren'Py's transitions as the template's. Stories keep the names, and `config.transitions` says how
//! each one plays: a `define charamove = MoveTransition(1.0)` stays `with charamove`.

use crate::atl::{Scope, Val, arguments, num};
use crate::expr::{Tok, quote, tokenize};

/// How a transition plays here.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Played {
    /// Its value in `config.transitions`.
    pub luau: String,
    pub time: f64,
    /// The image of the game that it follows.
    pub mask: Option<String>,
    /// What it lost on the way.
    pub note: Option<String>,
}

impl Played {
    fn new(luau: String, time: f64) -> Self {
        Self { luau, time, mask: None, note: None }
    }
}

/// The classes they are made of, which a script can give a name anywhere.
pub(crate) const CLASSES: &[&str] = &[
    "AlphaDissolve",
    "ComposeTransition",
    "CropMove",
    "Dissolve",
    "Fade",
    "ImageDissolve",
    "MoveTransition",
    "MultipleTransition",
    "OldMoveTransition",
    "Pixellate",
    "PushMove",
    "Swing",
];

/// Ren'Py's own that the template has as well, by name.
fn of_template(name: &str) -> Option<f64> {
    let side = |rest: &str| ["left", "right", "top", "bottom"].contains(&rest);
    match name {
        "fade" | "blinds" | "wipeleft" | "wiperight" | "wipeup" | "wipedown" => Some(1.0),
        "dissolve" | "move" | "ease" => Some(0.5),
        "hpunch" | "vpunch" => Some(0.275),
        _ => ["movein", "moveout", "easein", "easeout"]
            .iter()
            .any(|way| name.strip_prefix(way).is_some_and(side))
            .then_some(0.5),
    }
}

/// How long the rest of Ren'Py's own take.
fn of_renpy(name: &str) -> Option<f64> {
    let one_of = |start: &str, ends: &[&str]| name.strip_prefix(start).is_some_and(|end| ends.contains(&end));
    let sides = ["left", "right", "up", "down", "top", "bottom"];
    if ["squares", "pixellate", "swing", "irisin", "irisout"].contains(&name)
        || ["slide", "slideaway", "push"].iter().any(|start| one_of(start, &sides))
    {
        Some(1.0)
    } else {
        one_of("zoom", &["in", "out", "inout"]).then_some(0.5)
    }
}

fn dissolve(time: f64) -> Played {
    let luau = if time == 0.5 {
        "config.transitions.dissolve".into()
    } else {
        format!("{{ shader = \"shaders/dissolve.wgsl\", time = {} }}", num(time))
    };
    Played::new(luau, time)
}

fn similar(what: &str, time: f64) -> Played {
    let note = format!("plays as a dissolve: `{what}` has no counterpart in the template");
    Played { note: Some(note), ..dissolve(time) }
}

/// Where the new game has the image that a transition follows.
pub(crate) fn mask_path(file: &str) -> String {
    format!("masks/{}", file.rsplit('/').next().unwrap_or(file))
}

/// Out to a color, `hold` seconds of it, and in.
fn fade(out: f64, hold: f64, back: f64, color: [f64; 3]) -> Played {
    let time = out + hold + back;
    let luau = if (out, hold, back, color) == (0.5, 0.0, 0.5, [0.0; 3]) {
        "config.transitions.fade".into()
    } else {
        let share = |part: f64| if time > 0.0 { part / time } else { 0.0 };
        let mut params = color.map(num).join(", ");
        if out != back || hold > 0.0 {
            params.push_str(&format!(", {}, {}", num(share(out).max(0.001)), num(share(hold))));
        }
        format!("{{ shader = \"shaders/fade.wgsl\", time = {}, params = {{ {params} }} }}", num(time))
    };
    Played::new(luau, time)
}

/// `"#f00"`, `Solid("#f00")` or `(255, 0, 0)` as linear light.
fn color(scope: &Scope, toks: &[Tok]) -> Option<[f64; 3]> {
    let toks = match toks {
        [Tok::Ident(solid), Tok::Open('('), color @ .., Tok::Close(')')] if solid == "Solid" => color,
        _ => toks,
    };
    let parts: Vec<f64> = match scope.value(toks)? {
        Val::Str(hex) => {
            let hex = hex.strip_prefix('#')?.to_string();
            let long = hex.len() >= 6;
            let digits: Vec<f64> = hex.chars().filter_map(|c| c.to_digit(16)).map(f64::from).collect();
            if long {
                digits.chunks(2).filter_map(|c| Some(c[0] * 16.0 + c.get(1)?)).collect()
            } else {
                digits.iter().map(|d| d * 17.0).collect()
            }
        }
        Val::List(parts) => parts.iter().filter_map(Val::number).collect(),
        _ => return None,
    };
    let linear = |c: f64| {
        let c = c / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    let [r, g, b, ..] = parts[..] else { return None };
    Some([r, g, b].map(linear))
}

/// The one for what the import cannot read.
pub(crate) fn unknown() -> Played {
    Played { note: Some("plays as a dissolve: it is made in Python".into()), ..dissolve(0.5) }
}

/// How the transition of an expression plays: a name, a call, or a dict with one for a layer.
pub(crate) fn resolve(scope: &Scope, toks: &[Tok]) -> Option<Played> {
    follow(scope, toks, 0)
}

fn follow(scope: &Scope, toks: &[Tok], depth: usize) -> Option<Played> {
    if depth > 8 {
        return None;
    }
    let follow = |toks: &[Tok]| follow(scope, toks, depth + 1);
    let (name, args) = match toks {
        [Tok::Ident(name)] => {
            if let Some(value) = scope.defines.get(name) {
                return follow(&tokenize(value).ok()?);
            }
            if let Some(played) = scope.families.get(name) {
                return Some(played.clone());
            }
            if let Some(time) = of_template(name) {
                return Some(Played::new(format!("config.transitions.{name}"), time));
            }
            return Some(similar(name, of_renpy(name)?));
        }
        // `persistent.fast`.
        [Tok::Ident(a), Tok::Op(dot), Tok::Ident(b)] if dot == "." => {
            return follow(&tokenize(scope.defines.get(&format!("{a}.{b}"))?).ok()?);
        }
        // `{ 'master': dissolve }` is for one layer, and there is only one here.
        [Tok::Open('{'), Tok::Str(_), Tok::Colon, layer @ ..] => return follow(arguments(layer).first()?),
        [Tok::Ident(name), Tok::Open('('), inner @ .., Tok::Close(')')] => (name.as_str(), arguments(inner)),
        _ => return None,
    };
    let named = |a: &[Tok]| matches!(a, [Tok::Ident(_), Tok::Op(eq), ..] if eq == "=");
    let arg = |place: usize, name: &str| {
        let with_name = args.iter().find_map(|a| match a {
            [Tok::Ident(k), Tok::Op(_), value @ ..] if named(a) && k == name => Some(value),
            _ => None,
        });
        with_name.or_else(|| args.iter().filter(|a| !named(a)).nth(place).copied())
    };
    let number = |place: usize, name: &str| scope.value(arg(place, name)?)?.number();
    Some(match name {
        "Dissolve" => dissolve(number(0, "time")?),
        "Fade" => {
            let color = arg(9, "color").and_then(|c| color(scope, c)).unwrap_or_default();
            fade(number(0, "out_time")?, number(1, "hold_time")?, number(2, "in_time")?, color)
        }
        "MoveTransition" | "OldMoveTransition" => {
            let time = number(0, "delay")?;
            let ease =
                ["time_warp", "enter_time_warp", "leave_time_warp"].iter().find_map(|warp| {
                    match arg(9, warp)? {
                        [.., Tok::Ident(warp)] => time_warp(scope, warp),
                        _ => None,
                    }
                });
            let mut luau = format!("{{ move = true, time = {}", num(time));
            if let Some(ease) = ease.filter(|e| *e != "linear") {
                luau.push_str(&format!(", ease = \"{ease}\""));
            }
            for (key, name) in [("enter", "enter"), ("leave", "leave")] {
                let side = match arg(9, name) {
                    Some([Tok::Ident(place)]) => side(scope, place),
                    _ => None,
                };
                luau.extend(side.map(|s| format!(", {key} = {s}")));
            }
            Played::new(luau + " }", time)
        }
        "CropMove" => {
            let time = number(0, "time")?;
            let mode = match arg(1, "mode") {
                Some([Tok::Str(mode)]) => mode.as_str(),
                _ => "slideright",
            };
            match ["wiperight", "wipeleft", "wipedown", "wipeup"].iter().position(|m| *m == mode) {
                Some(m) => {
                    let wipe = "{ shader = \"shaders/wipe.wgsl\"";
                    Played::new(format!("{wipe}, time = {}, params = {{ {m}, 0.15 }} }}", num(time)), time)
                }
                None => similar(mode, time),
            }
        }
        // The light parts of the image change first, or the dark ones.
        "ImageDissolve" => {
            let time = number(1, "time")?;
            let (file, tiled) = match arg(0, "image") {
                Some([Tok::Str(file)]) => (file, false),
                Some([Tok::Ident(tile), Tok::Open('('), Tok::Str(file), Tok::Close(')')])
                    if tile == "Tile" =>
                {
                    (file, true)
                }
                _ => return Some(similar(name, time)),
            };
            let reversed = matches!(arg(9, "reverse"), Some([Tok::Ident(yes)]) if yes == "True");
            let mode = if reversed { 4 } else { 6 };
            let soft = number(2, "ramplen").unwrap_or(8.0) / 256.0;
            let mut params = format!("{mode}, {}", num(soft));
            // A tile covers the screen this many times.
            if let Some((w, h)) = tiled.then(|| scope.image_size(file)).flatten() {
                params.push_str(&format!(", {}, {}", num(scope.size.0 / w), num(scope.size.1 / h)));
            }
            let luau = format!(
                "{{ shader = \"shaders/wipe.wgsl\", time = {}, params = {{ {params} }}, mask = {} }}",
                num(time),
                quote(&mask_path(file))
            );
            Played { mask: Some(file.clone()), ..Played::new(luau, time) }
        }
        "AlphaDissolve" => similar(name, number(1, "delay").unwrap_or(1.0)),
        "Pixellate" | "PushMove" => similar(name, number(0, "time")?),
        "Swing" => similar(name, number(0, "delay").unwrap_or(1.0)),
        // Two at once: what moves is moved, and what changed shows at once.
        "ComposeTransition" => {
            let moved = ["after", "before"].iter().find_map(|side| follow(arg(9, side)?));
            moved.or_else(|| follow(arg(0, "trans")?))?
        }
        // Old picture, transition, next picture and so on. Some only wait, or play a sound.
        "MultipleTransition" => {
            let Some([Tok::Open('['), list @ ..]) = arg(0, "args") else { return None };
            let list = arguments(list);
            let changes = (1..list.len().saturating_sub(1)).step_by(2).filter(|i| list[i - 1] != list[i + 1]);
            let changes: Vec<(Played, Option<[f64; 3]>)> =
                changes.filter_map(|i| Some((follow(list[i])?, color(scope, list[i + 1])))).collect();
            match &changes[..] {
                [(out, Some(color)), (back, _), ..] => fade(out.time, 0.0, back.time, *color),
                [(one, _), ..] => one.clone(),
                [] => return None,
            }
        }
        _ => return follow(&scope.functions.get(name)?.returns(&args)),
    })
}

/// Ren'Py's names for the easing of moves (`_ease_in_time_warp`, `_warper.easein`).
fn time_warp(scope: &Scope, name: &str) -> Option<&'static str> {
    let name = name.strip_suffix("_time_warp").map_or(name.to_string(), |n| n.replace("_ease_", "ease"));
    scope.ease(name.trim_start_matches('_')).map(|(ease, _)| ease)
}

/// A side that characters come from or go to.
fn side(scope: &Scope, place: &str) -> Option<String> {
    let at = scope.place(place)?;
    let of = |key: &str| at.get(key).and_then(Val::number).unwrap_or(0.0);
    let mut out = format!("pos_x = {}, anchor_x = {}", num(of("xpos")), num(of("xanchor")));
    // Off to the side they stay at their height.
    if (of("ypos"), of("yanchor")) != (1.0, 1.0) {
        out.push_str(&format!(", pos_y = {}, anchor_y = {}", num(of("ypos")), num(of("yanchor"))));
    }
    Some(format!("{{ {out} }}"))
}

/// `define.move_transitions("charamove", 1.0, ...)`: a whole family like Ren'Py's `move`, by name.
pub(crate) fn family(scope: &Scope, args: &[&[Tok]]) -> Vec<(String, Played)> {
    let [[Tok::Str(prefix)], time, warps @ ..] = args else { return Vec::new() };
    let Some(time) = scope.value(time).as_ref().and_then(Val::number) else { return Vec::new() };
    let warp = |place: usize, name: &str| {
        let with_name = warps.iter().find_map(|a| match a {
            [Tok::Ident(k), Tok::Op(_), .., Tok::Ident(warp)] if k == name => Some(warp),
            _ => None,
        });
        let in_place = || match warps.get(place) {
            Some([Tok::Ident(warp)]) => Some(warp),
            _ => None,
        };
        let ease = time_warp(scope, with_name.or_else(in_place)?)?;
        (ease != "linear").then(|| format!(", ease = \"{ease}\""))
    };
    let head =
        |ease: Option<String>| format!("{{ move = true, time = {}{}", num(time), ease.unwrap_or_default());
    let played = |luau: String| Played::new(luau + " }", time);
    let mut out = vec![(prefix.clone(), played(head(warp(0, "time_warp"))))];
    for (side, place) in [
        ("left", "{ pos_x = 0, anchor_x = 1 }"),
        ("right", "{ pos_x = 1, anchor_x = 0 }"),
        ("top", "{ pos_y = 0, anchor_y = 1 }"),
        ("bottom", "{ pos_y = 1, anchor_y = 0 }"),
    ] {
        let enter = head(warp(1, "in_time_warp"));
        let leave = head(warp(2, "out_time_warp"));
        out.push((format!("{prefix}in{side}"), played(format!("{enter}, enter = {place}"))));
        out.push((format!("{prefix}out{side}"), played(format!("{leave}, leave = {place}"))));
    }
    out
}

/// What the story calls a transition: its name, or one made of the call (`Dissolve(1.5)` is
/// `dissolve_1_5`), without the names of its options.
pub(crate) fn name(toks: &[Tok]) -> String {
    let word = |t: &Tok| match t {
        Tok::Num(n) => Some(n.parse().map_or(n.clone(), num)),
        Tok::Ident(w) => Some(w.clone()),
        Tok::Str(s) => Some(s.rsplit('/').next().unwrap_or(s).split('.').next().unwrap_or(s).to_string()),
        _ => None,
    };
    if let [Tok::Ident(_), Tok::Op(_), Tok::Ident(name)] = toks {
        return name.clone();
    }
    let option = |i: usize| matches!(toks.get(i + 1), Some(Tok::Op(eq)) if eq == "=");
    let words = toks.iter().enumerate().filter(|(i, _)| !option(*i)).filter_map(|(_, t)| word(t));
    let words = words.collect::<Vec<_>>().join("_").replace('#', "");
    let clean = words.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' });
    let name: String = clean.collect();
    if toks.len() > 1 { name.to_lowercase() } else { name }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logical_lines;

    fn scope() -> Scope {
        let mut s = Scope::default();
        for (name, value) in [
            ("locationchange", "dissolve"),
            ("persistent.fast", "{ 'master' : Dissolve(0.2) }"),
            ("flash", "Fade(0.25, 0, 0.75, color=\"#fff\")"),
            ("loud", "MultipleTransition([ False, partial(Sound, \"x.ogg\"), False, flash, True ])"),
            ("timeskip", "MultipleTransition([ False, squares, Solid(\"#000\"), Dissolve(2.0), True ])"),
            ("both", "MultipleTransition([False, dissolve_move(1.0), True, Pause(0), True])"),
            ("itself", "itself"),
        ] {
            s.add_define(name, value, "t.rpy", 1);
        }
        let lines = logical_lines(
            "def dissolve_move(time, time_warp=_ease_time_warp):\n    return ComposeTransition(Dissolve(time), before=MoveTransition(time, time_warp=time_warp, old=True), after=MoveTransition(time, time_warp=time_warp))\n",
        );
        s.add_function(&lines[0].text["def ".len()..], &lines[1..]);
        s
    }

    #[test]
    fn transitions_play_as_they_did() {
        let s = scope();
        let check = |src: &str, luau: &str, time: f64| {
            let p = resolve(&s, &tokenize(src).unwrap()).unwrap_or_else(|| panic!("{src}"));
            assert_eq!((p.luau.as_str(), p.time, p.note), (luau, time, None), "{src}");
        };
        check("dissolve", "config.transitions.dissolve", 0.5);
        check("locationchange", "config.transitions.dissolve", 0.5);
        check("moveinleft", "config.transitions.moveinleft", 0.5);
        check("Dissolve(.5)", "config.transitions.dissolve", 0.5);
        check("Dissolve(2)", "{ shader = \"shaders/dissolve.wgsl\", time = 2 }", 2.0);
        check("persistent.fast", "{ shader = \"shaders/dissolve.wgsl\", time = 0.2 }", 0.2);
        check("Fade(0.5, 0, 0.5)", "config.transitions.fade", 1.0);
        check("Fade(1, 0, 1)", "{ shader = \"shaders/fade.wgsl\", time = 2, params = { 0, 0, 0 } }", 2.0);
        let flash = "{ shader = \"shaders/fade.wgsl\", time = 1, params = { 1, 1, 1, 0.25, 0 } }";
        check("flash", flash, 1.0);
        check("loud", flash, 1.0);
        check(
            "Fade(0.5, 1.0, 0.5, color=(255, 0, 0, 255))",
            "{ shader = \"shaders/fade.wgsl\", time = 2, params = { 1, 0, 0, 0.25, 0.5 } }",
            2.0,
        );
        check(
            "timeskip",
            "{ shader = \"shaders/fade.wgsl\", time = 3, params = { 0, 0, 0, 0.33333, 0 } }",
            3.0,
        );
        check(
            "MoveTransition(1.5, enter=offscreenright, time_warp=_warper.easein_quad)",
            "{ move = true, time = 1.5, ease = \"out_quad\", enter = { pos_x = 1, anchor_x = 0 } }",
            1.5,
        );
        check("both", "{ move = true, time = 1, ease = \"in_out_sine\" }", 1.0);
        check(
            "CropMove(5.0, \"wipeleft\")",
            "{ shader = \"shaders/wipe.wgsl\", time = 5, params = { 1, 0.15 } }",
            5.0,
        );
    }

    #[test]
    fn some_only_look_similar() {
        let s = scope();
        let note = |src: &str| resolve(&s, &tokenize(src).unwrap()).map(|p| (p.time, p.note.unwrap()));
        assert_eq!(note("squares").unwrap().0, 1.0);
        assert!(note("ImageDissolve(eye(), 2.0)").unwrap().1.contains("`ImageDissolve` has no counterpart"));
        assert!(note("irisout").is_some());
        for unknown in ["spin", "itself", "Sound(\"x.ogg\")", "dissolve if fast else None"] {
            assert_eq!(resolve(&s, &tokenize(unknown).unwrap()), None, "{unknown}");
        }
    }

    #[test]
    fn wipes_follow_the_image() {
        let dir = std::env::temp_dir().join(format!("kulisa-renpy-mask-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("images")).unwrap();
        // The start of a 64 x 36 PNG.
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x40\0\0\0\x24\x08";
        std::fs::write(dir.join("images/dots.png"), png).unwrap();
        let s = Scope { game: dir.clone(), size: (1280.0, 720.0), ..Default::default() };
        let check = |src: &str, file: &str, params: &str| {
            let p = resolve(&s, &tokenize(src).unwrap()).unwrap();
            assert_eq!((p.mask.as_deref(), p.time, p.note), (Some(file), 2.0, None), "{src}");
            let mask = mask_path(file);
            assert_eq!(
                p.luau,
                format!(
                    "{{ shader = \"shaders/wipe.wgsl\", time = 2, params = {{ {params} }}, mask = \"{mask}\" }}"
                )
            );
        };
        check("ImageDissolve(\"gui/eye.png\", 2.0, 64)", "gui/eye.png", "6, 0.25");
        check("ImageDissolve(\"eye.png\", 2.0, reverse=True)", "eye.png", "4, 0.03125");
        check("ImageDissolve(Tile(\"dots.png\"), 2.0, 64)", "dots.png", "6, 0.25, 20, 20");
        check("ImageDissolve(Tile(\"gone.png\"), 2.0, 64)", "gone.png", "6, 0.25");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn families_and_names() {
        let s = scope();
        let toks =
            tokenize("\"charamove\", 1.0, _ease_time_warp, _ease_in_time_warp, _ease_out_time_warp").unwrap();
        let all = family(&s, &arguments(&toks));
        assert_eq!(all.len(), 9);
        assert_eq!((all[0].0.as_str(), all[0].1.time), ("charamove", 1.0));
        assert_eq!(all[0].1.luau, "{ move = true, time = 1, ease = \"in_out_sine\" }");
        let out = all.iter().find(|(n, _)| n == "charamoveoutleft").unwrap();
        assert_eq!(
            out.1.luau,
            "{ move = true, time = 1, ease = \"in_sine\", leave = { pos_x = 0, anchor_x = 1 } }"
        );

        let called = |src: &str| name(&tokenize(src).unwrap());
        assert_eq!(called("Dissolve(1.50)"), "dissolve_1_5");
        assert_eq!(called("charaMove"), "charaMove");
        assert_eq!(called("persistent.fast"), "fast");
        assert_eq!(called("Fade(.5, 0, 1, color=\"#fff\")"), "fade_0_5_0_1_fff");
    }
}
