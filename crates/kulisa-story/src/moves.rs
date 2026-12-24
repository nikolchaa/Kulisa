//! Movement: the lines of a `transform`, and those under a `show` or `scene`.

use std::collections::{BTreeMap, HashMap};

use kulisa_core::{Ease, Value};

use crate::ast::Transform;
use crate::diag::{Diagnostic, Loc, suggest};
use crate::lex::Cursor;

/// Where something stands and how it looks there, by name: `pos_x` and `pos_y` (the point of the
/// screen it stands on, as shares of its width and height), `anchor_x` and `anchor_y` (the point
/// of the picture that is there), `x` and `y` (moved from there, in pixels), `rotation`
/// (radians), `scale_x`, `scale_y` and `opacity`.
pub type Pose = BTreeMap<String, f64>;

/// The values that a named place stands for.
pub(crate) const PLACE: [&str; 4] = ["pos_x", "pos_y", "anchor_x", "anchor_y"];

/// The words of a line, and the values they set.
const WORDS: &[(&str, &[&str])] = &[
    ("x", &["x"]),
    ("y", &["y"]),
    ("pos_x", &["pos_x"]),
    ("pos_y", &["pos_y"]),
    ("align_x", &["pos_x", "anchor_x"]),
    ("align_y", &["pos_y", "anchor_y"]),
    ("anchor_x", &["anchor_x"]),
    ("anchor_y", &["anchor_y"]),
    ("rotation", &["rotation"]),
    ("scale", &["scale_x", "scale_y"]),
    ("scale_x", &["scale_x"]),
    ("scale_y", &["scale_y"]),
    ("opacity", &["opacity"]),
];

/// Ren'Py's words for the same, which people who know it will try.
const RENPY: &[(&str, &str)] = &[
    ("xoffset", "x"),
    ("yoffset", "y"),
    ("xpos", "pos_x"),
    ("ypos", "pos_y"),
    ("xalign", "align_x"),
    ("yalign", "align_y"),
    ("xanchor", "anchor_x"),
    ("yanchor", "anchor_y"),
    ("rotate", "rotation"),
    ("zoom", "scale"),
    ("xzoom", "scale_x"),
    ("yzoom", "scale_y"),
    ("alpha", "opacity"),
    ("ease", "in_out_sine"),
    ("easein", "out_sine"),
    ("easeout", "in_sine"),
];

/// What a `transform` does, and the lines under a `show` or `scene`.
#[derive(Clone, Debug, PartialEq)]
pub struct Moves {
    /// One per line, played one after another. The movements of a line (with commas between
    /// them) run at the same time.
    pub steps: Vec<Vec<Movement>>,
    /// How many times to play them; 0 forever (`repeat` with no number).
    pub times: u32,
}

/// `at left x 30 over 0.5 out_quad`: values that are reached together, or a wait without any.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Movement {
    /// The named place it goes to. The `values` count on top of it.
    pub at: Option<String>,
    pub values: Pose,
    /// In seconds; 0 at once.
    pub time: f64,
    pub ease: Option<String>,
}

impl Movement {
    /// The names of the values it changes.
    fn changes(&self) -> impl Iterator<Item = &str> {
        let place = PLACE.iter().copied().filter(|_| self.at.is_some());
        self.values.keys().map(String::as_str).chain(place)
    }
}

impl Moves {
    /// Whether they name a point of the screen, and not only movement from where something is.
    pub(crate) fn go_places(&self) -> bool {
        self.steps.iter().flatten().any(|m| m.changes().any(|v| PLACE.contains(&v)))
    }

    /// Whether they only set values at once, so that steps can go to them like to a place.
    pub(crate) fn still(&self) -> bool {
        self.times == 1 && self.steps.iter().flatten().all(|m| m.time == 0.0)
    }

    /// Where they end: the last place, and the values on top of it.
    pub(crate) fn end(&self) -> Movement {
        let mut end = Movement::default();
        for m in self.steps.iter().flatten() {
            if m.at.is_some() {
                end.at = m.at.clone();
                end.values.retain(|value, _| !PLACE.contains(&value.as_str()));
            }
            end.values.extend(m.values.clone());
        }
        end
    }

    /// The same with the values of `transforms` that stand after `at`, one level deep. None when
    /// there are none.
    pub(crate) fn with_places(&self, transforms: &HashMap<String, Transform>) -> Option<Moves> {
        let own = |m: &Movement| m.at.as_ref().and_then(|at| transforms.get(at)).map(|t| t.moves.end());
        self.steps.iter().flatten().find_map(own)?;
        let step = |step: &Vec<Movement>| {
            let mut out = step.clone();
            for (i, m) in out.iter_mut().enumerate() {
                let Some(mut place) = own(m) else { continue };
                // What the line says itself counts more.
                let others = step.iter().enumerate().filter(|(j, _)| *j != i).flat_map(|(_, m)| m.changes());
                for value in others {
                    place.values.remove(value);
                }
                place.values.append(&mut m.values);
                (m.at, m.values) = (place.at, place.values);
            }
            out
        };
        Some(Moves { steps: self.steps.iter().map(step).collect(), times: self.times })
    }

    /// As `kulisa.animate` takes them: `{ steps, times }`, where a step is `{ props, time, ease }`
    /// or a list of those.
    pub fn to_value(&self) -> Value {
        let movement = |m: &Movement| {
            let values = m.values.iter().map(|(name, v)| (name.clone(), Value::Float(*v)));
            let props = Value::Map(values.collect());
            let props = if let Some(at) = &m.at { props.with("at", at.as_str()) } else { props };
            Value::map().with("props", props).with("time", m.time).with("ease", m.ease.clone())
        };
        let step = |step: &Vec<Movement>| match &step[..] {
            [one] => movement(one),
            several => Value::List(several.iter().map(movement).collect()),
        };
        Value::map()
            .with("steps", Value::List(self.steps.iter().map(step).collect()))
            .with("times", self.times)
    }

    pub fn from_value(v: &Value) -> Option<Moves> {
        let movement = |v: &Value| {
            let props = v.get("props");
            Movement {
                at: props.get("at").as_str().map(str::to_string),
                values: pose(props),
                time: v.get("time").as_float().unwrap_or(0.0),
                ease: v.get("ease").as_str().map(str::to_string),
            }
        };
        let step = |v: &Value| match v {
            Value::List(several) => several.iter().map(movement).collect(),
            one => vec![movement(one)],
        };
        let steps: Vec<_> = v.get("steps").as_list().iter().map(step).collect();
        let times = v.get("times").as_int()? as u32;
        (!steps.is_empty()).then_some(Moves { steps, times })
    }
}

/// The numbers of a map.
pub(crate) fn pose(v: &Value) -> Pose {
    match v {
        Value::Map(m) => m.iter().filter_map(|(name, v)| Some((name.clone(), v.as_float()?))).collect(),
        _ => Pose::new(),
    }
}

/// Reads one line, like `at left x 30 over 0.5 out_quad, opacity 1 over 0.2`. The names after `at`
/// go into `places`.
pub(crate) fn step(c: &mut Cursor, places: &mut Vec<(String, Loc)>) -> Result<Vec<Movement>, Diagnostic> {
    let mut step: Vec<Movement> = Vec::new();
    loop {
        c.skip_ws();
        let start = c.loc();
        let m = movement(c, places)?;
        if let Some(value) = m.changes().find(|v| step.iter().any(|other| other.changes().any(|o| o == *v))) {
            return Err(c.error_at(start, format!("`{value}` is in two movements of this line")));
        }
        step.push(m);
        if !c.eat(',') {
            return Ok(step);
        }
    }
}

fn movement(c: &mut Cursor, places: &mut Vec<(String, Loc)>) -> Result<Movement, Diagnostic> {
    let mut m = Movement::default();
    let mut words = Vec::new();
    while !c.keyword("over") {
        c.skip_ws();
        let start = c.loc();
        let Some(word) = c.ident(false) else {
            if words.is_empty() {
                return Err(c.error("expected a property, like `y -20 over 0.5`"));
            }
            // Without `over`, it happens at once.
            return Ok(m);
        };
        if words.contains(&word) {
            return Err(c.error_at(start, format!("`{word}` is in this movement twice")));
        }
        if word == "at" {
            c.skip_ws();
            let loc = c.loc();
            let place = c.ident(false).filter(|name| name != "over");
            let place = place.ok_or_else(|| c.error("expected a place after `at`, like `at left`"))?;
            places.push((place.clone(), loc));
            m.at = Some(place);
        } else if let Some((_, values)) = WORDS.iter().find(|(w, _)| *w == word) {
            let sign = if c.eat('-') { -1.0 } else { 1.0 };
            let number: f64 =
                c.number().ok_or_else(|| c.error(format!("expected a number after `{word}`")))?;
            // Stories write degrees.
            let number = sign * if word == "rotation" { number.to_radians() } else { number };
            m.values.extend(values.iter().map(|v| (v.to_string(), number)));
        } else {
            let ease = ours(&word).unwrap_or(&word);
            let help = if Ease::from_name(ease).is_some() {
                format!("the ease comes last, like `pos_x 0.7 over 0.5 {ease}`")
            } else {
                help(&word, ["at"].into_iter().chain(WORDS.iter().map(|(name, _)| *name)))
            };
            return Err(c.error_at(start, format!("unknown property `{word}`; {help}")));
        }
        words.push(word);
    }
    if words.is_empty() {
        return Err(c.error("expected a property before `over`, like `y -20 over 0.5`"));
    }
    m.time = c.number().ok_or_else(|| c.error("expected seconds after `over`"))?;
    c.skip_ws();
    let start = c.loc();
    m.ease = c.ident(false);
    if let Some(name) = &m.ease
        && Ease::from_name(name).is_none()
    {
        let help = help(name, Ease::NAMES.iter().map(|(name, _)| *name));
        return Err(c.error_at(start, format!("unknown ease `{name}`; {help}")));
    }
    Ok(m)
}

/// Kulisa's word for one of Ren'Py's.
fn ours(word: &str) -> Option<&'static str> {
    RENPY.iter().find(|(theirs, _)| *theirs == word).map(|(_, ours)| *ours)
}

/// What to write for an unknown word, where only `names` can stand.
fn help<'a>(word: &str, names: impl Iterator<Item = &'a str> + Clone) -> String {
    if let Some(ours) = ours(word) {
        format!("Ren'Py's `{word}` is `{ours}` here")
    } else if let Some(near) = suggest(word, names.clone()) {
        format!("did you mean `{near}`?")
    } else {
        format!("it can be {}", names.collect::<Vec<_>>().join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    /// The movement under a `transform`.
    fn moves(lines: &str) -> Moves {
        let src = format!("transform t:\n{lines}");
        let file = parse("t.kulisa", &src).unwrap_or_else(|e| panic!("{src}\n{}", e[0]));
        (*file.transforms[0].moves).clone()
    }

    fn values(m: &Movement) -> Vec<(&str, f64)> {
        m.values.iter().map(|(name, v)| (name.as_str(), *v)).collect()
    }

    #[test]
    fn lines_are_steps_and_commas_are_movements_at_once() {
        let m = moves(
            "    at left x -30 over 0.5 out_quad, opacity 1 over 2\n    pause 1\n    scale 2 rotation 180\n    align_x 0.25 pos_y -0.5\n    repeat 3\n",
        );
        assert_eq!((m.steps.len(), m.times), (4, 3));
        let [a, b] = &m.steps[0][..] else { panic!("{:?}", m.steps[0]) };
        assert_eq!((a.at.as_deref(), values(a)), (Some("left"), vec![("x", -30.0)]));
        assert_eq!((a.time, a.ease.as_deref()), (0.5, Some("out_quad")));
        assert_eq!((values(b), b.time, &b.ease), (vec![("opacity", 1.0)], 2.0, &None));
        assert_eq!(m.steps[1], [Movement { time: 1.0, ..Default::default() }]);
        let half_turn = std::f64::consts::PI;
        assert_eq!(values(&m.steps[2][0]), [("rotation", half_turn), ("scale_x", 2.0), ("scale_y", 2.0)]);
        assert_eq!(m.steps[2][0].time, 0.0, "without `over`, at once");
        assert_eq!(values(&m.steps[3][0]), [("anchor_x", 0.25), ("pos_x", 0.25), ("pos_y", -0.5)]);

        assert_eq!(Moves::from_value(&m.to_value()), Some(m));
        assert_eq!(moves("    y 1\n    repeat\n").times, 0);
        assert_eq!(Moves::from_value(&Value::Nil), None);
    }

    #[test]
    fn errors_show_the_line_and_what_to_write() {
        let check = |line: &str, col: usize, want: &str| {
            let e = parse("t.kulisa", &format!("transform t:\n    {line}\n")).unwrap_err().remove(0);
            assert!(e.message.contains(want), "{line}\n{e}");
            assert_eq!(
                (e.loc.line, e.loc.col, e.line_text),
                (2, 5 + col, format!("    {line}")),
                "{}",
                e.message
            );
        };
        check("wiggle 3 over 1", 0, "unknown property `wiggle`; it can be at, x, y, pos_x, ");
        check("scal 3 over 1", 0, "unknown property `scal`; did you mean `scale`?");
        check("x 1 scal 3", 4, "did you mean `scale`?");
        check("y 3 over 1 springy", 11, "unknown ease `springy`; it can be linear, ");
        check("y 3 over 1 out_quat", 11, "did you mean `out_quad`?");
        check("y over 1", 2, "expected a number after `y`");
        check("y 1 over", 8, "expected seconds");
        check("over 1", 4, "expected a property before `over`");
        check("at over 1", 7, "expected a place after `at`");
        check("y 1 y 2", 4, "`y` is in this movement twice");
        check("x 1 over 1, y 1 x 2", 12, "`x` is in two movements of this line");
        check("at left over 1, pos_y 0.5", 16, "`pos_y` is in two movements of this line");
        check("y 1 over 1 out_quad 2", 20, "unexpected `2`");
        check("y 1,", 4, "expected a property");
        check("repeat 1.5", 10, "whole number");
        // What people who know Ren'Py write.
        check("xpos 0.5", 0, "Ren'Py's `xpos` is `pos_x` here");
        check("linear 1.0 xalign 0.5", 0, "the ease comes last, like `pos_x 0.7 over 0.5 linear`");
        check("easein 1.0 xalign 0.5", 0, "the ease comes last, like `pos_x 0.7 over 0.5 out_sine`");
        check("x 1 over 1 ease", 11, "Ren'Py's `ease` is `in_out_sine` here");
    }
}
