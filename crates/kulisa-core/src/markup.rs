//! Inline text markup: `{b}bold{/b}`, `{color=#e8a0bf}…{/color}`, `{wave}…{/wave}`,
//! `{ruby=ふりがな}漢字{/ruby}`, `{w=0.5}` pauses and more. `{{` is a literal brace.

use std::ops::Range;

use crate::Color;

/// Font size: relative to the text's base size, or absolute pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    Scale(f32),
    Px(f32),
}

/// Style of a run of text. Defaults mean "inherit from the text box".
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub color: Option<Color>,
    pub size: Size,
    pub font: Option<String>,
    /// Vertical wave amplitude in ems.
    pub wave: Option<f32>,
    /// Random jitter amplitude in ems.
    pub shake: Option<f32>,
    /// Typewriter speed multiplier.
    pub speed: f32,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            bold: false,
            italic: false,
            color: None,
            size: Size::Scale(1.0),
            font: None,
            wave: None,
            shake: None,
            speed: 1.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    /// Byte range in [`Rich::text`].
    pub range: Range<usize>,
    pub style: Style,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ruby {
    /// Byte range of the base text in [`Rich::text`].
    pub base: Range<usize>,
    pub text: String,
}

/// Parsed markup: plain text plus styled spans, ruby annotations and typewriter pauses.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rich {
    pub text: String,
    /// Cover all of `text`, in order, without gaps.
    pub spans: Vec<Span>,
    pub ruby: Vec<Ruby>,
    /// `(byte offset, seconds)`: the typewriter waits before revealing that byte.
    pub pauses: Vec<(usize, f32)>,
}

/// A markup error with the byte offset in the source.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkupError {
    pub offset: usize,
    pub message: String,
    /// Only the tag's partner is missing: `{b}` is never closed, or `{/b}` closes nothing.
    pub unpaired: bool,
}

fn error(offset: usize, message: impl Into<String>) -> MarkupError {
    MarkupError { offset, message: message.into(), unpaired: false }
}

impl std::fmt::Display for MarkupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "at byte {}: {}", self.offset, self.message)
    }
}

impl std::error::Error for MarkupError {}

/// A tag waiting for its closing `{/name}`.
struct OpenTag {
    name: String,
    /// Byte offset of the tag in the source, for errors.
    offset: usize,
    /// Style to restore when the tag closes.
    previous: Style,
    /// For `{ruby}`: where the base text starts and the reading.
    ruby: Option<(usize, String)>,
}

/// Every tag there is.
pub const TAGS: &[&str] = &["b", "i", "color", "size", "font", "wave", "shake", "speed", "ruby", "w"];

fn number(value: Option<&str>, tag: &str, offset: usize) -> Result<f32, MarkupError> {
    let v = value.ok_or_else(|| error(offset, format!("`{{{tag}}}` needs a value, e.g. `{{{tag}=1.5}}`")))?;
    v.trim()
        .parse::<f32>()
        .ok()
        .filter(|n| n.is_finite() && *n >= 0.0)
        .ok_or_else(|| error(offset, format!("`{v}` is not a valid number for `{{{tag}}}`")))
}

/// `text` as markup that shows it exactly like that, braces included.
pub fn escape(text: &str) -> String {
    text.replace('{', "{{").replace('}', "}}")
}

/// Joins a text's own parts and the values filled into it (marked `true`). Tags in a value work
/// like any other. Only when they break the text, as when a player types `A{b` as a name, does
/// the value show as typed.
pub fn fill(parts: &[(String, bool)]) -> String {
    let text: String = parts.iter().map(|(part, _)| part.as_str()).collect();
    if !parts.iter().any(|(part, value)| *value && part.contains('{')) || parse(&text).is_ok() {
        return text;
    }
    let shown = |(part, value): &(String, bool)| {
        if *value && parse(part).is_err() { escape(part) } else { part.clone() }
    };
    parts.iter().map(shown).collect()
}

/// Parses `source` into plain text and styles.
pub fn parse(source: &str) -> Result<Rich, MarkupError> {
    let mut rich = Rich::default();
    let mut stack: Vec<OpenTag> = Vec::new();
    let mut style = Style::default();
    let mut span_start = 0;

    let close_span = |rich: &mut Rich, style: &Style, start: &mut usize| {
        if rich.text.len() > *start {
            rich.spans.push(Span { range: *start..rich.text.len(), style: style.clone() });
            *start = rich.text.len();
        }
    };

    let mut chars = source.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '{' if chars.peek().map(|&(_, c)| c) == Some('{') => {
                chars.next();
                rich.text.push('{');
            }
            '}' if chars.peek().map(|&(_, c)| c) == Some('}') => {
                chars.next();
                rich.text.push('}');
            }
            '{' => {
                let end = source[i..]
                    .find('}')
                    .ok_or_else(|| error(i, "unclosed `{` (write `{{` for a literal brace)"))?;
                let tag = &source[i + 1..i + end];
                while chars.peek().is_some_and(|&(j, _)| j <= i + end) {
                    chars.next();
                }
                let (name, value) = match tag.split_once('=') {
                    Some((n, v)) => (n.trim(), Some(v.trim())),
                    None => (tag.trim(), None),
                };

                if let Some(closing) = name.strip_prefix('/') {
                    let wrong = match stack.last() {
                        None => Some(format!("`{{/{closing}}}` closes nothing")),
                        Some(OpenTag { name: open, .. }) if open != closing => {
                            Some(format!("`{{/{closing}}}` does not match the open `{{{open}}}`"))
                        }
                        _ => None,
                    };
                    if let Some(message) = wrong {
                        return Err(MarkupError { unpaired: true, ..error(i, message) });
                    }
                    close_span(&mut rich, &style, &mut span_start);
                    let OpenTag { previous, ruby, .. } = stack.pop().unwrap();
                    style = previous;
                    if let Some((start, text)) = ruby {
                        rich.ruby.push(Ruby { base: start..rich.text.len(), text });
                    }
                    continue;
                }

                if name == "w" {
                    let secs = number(value, "w", i)?;
                    rich.pauses.push((rich.text.len(), secs));
                    continue;
                }

                close_span(&mut rich, &style, &mut span_start);
                let previous = style.clone();
                let mut ruby = None;
                match name {
                    "b" => style.bold = true,
                    "i" => style.italic = true,
                    "color" => {
                        let v = value.unwrap_or_default();
                        style.color = Some(Color::hex(v).ok_or_else(|| {
                            error(i, format!("`{v}` is not a color; use `#rgb`, `#rrggbb` or `#rrggbbaa`"))
                        })?);
                    }
                    "size" => {
                        style.size = match value.and_then(|v| v.strip_suffix("px")) {
                            Some(px) => Size::Px(number(Some(px), "size", i)?),
                            None => Size::Scale(number(value, "size", i)?),
                        }
                    }
                    "font" => {
                        let font = value.filter(|v| !v.is_empty()).map(str::to_string);
                        style.font =
                            Some(font.ok_or_else(|| {
                                error(i, "`{font}` needs a family name, e.g. `{font=Inter}`")
                            })?)
                    }
                    "wave" => style.wave = Some(value.map_or(Ok(0.12), |_| number(value, "wave", i))?),
                    "shake" => style.shake = Some(value.map_or(Ok(0.04), |_| number(value, "shake", i))?),
                    "speed" => style.speed = number(value, "speed", i)?.max(0.01),
                    "ruby" => {
                        let text = value.filter(|v| !v.is_empty()).ok_or_else(|| {
                            error(i, "`{ruby}` needs its reading, e.g. `{ruby=かんじ}漢字{/ruby}`")
                        })?;
                        if stack.iter().any(|t| t.name == "ruby") {
                            return Err(error(i, "ruby cannot be nested"));
                        }
                        ruby = Some((rich.text.len(), text.to_string()));
                    }
                    _ => {
                        return Err(error(
                            i,
                            format!("unknown tag `{{{name}}}` (known: {})", TAGS.join(", ")),
                        ));
                    }
                }
                stack.push(OpenTag { name: name.to_string(), offset: i, previous, ruby });
            }
            c => rich.text.push(c),
        }
    }
    if let Some(OpenTag { name, offset, .. }) = stack.last() {
        let message = format!("`{{{name}}}` is never closed with `{{/{name}}}`");
        return Err(MarkupError { unpaired: true, ..error(*offset, message) });
    }
    close_span(&mut rich, &style, &mut span_start);
    Ok(rich)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_is_one_span() {
        let r = parse("Hello, world.").unwrap();
        assert_eq!(r.text, "Hello, world.");
        assert_eq!(r.spans, vec![Span { range: 0..13, style: Style::default() }]);
    }

    #[test]
    fn nested_styles_split_spans() {
        let r = parse("a{b}b{color=#f00}c{/color}d{/b}e").unwrap();
        assert_eq!(r.text, "abcde");
        let ranges: Vec<_> = r.spans.iter().map(|s| s.range.clone()).collect();
        assert_eq!(ranges, vec![0..1, 1..2, 2..3, 3..4, 4..5]);
        assert!(r.spans[2].style.bold && r.spans[2].style.color.is_some());
        assert!(r.spans[3].style.bold && r.spans[3].style.color.is_none());
        assert!(!r.spans[4].style.bold);
    }

    #[test]
    fn sizes_effects_and_speed() {
        let r = parse(
            "{size=2}x{/size}{size=40px}y{/size}{wave}z{/wave}{shake=0.1}!{/shake}{speed=0.5}s{/speed}",
        )
        .unwrap();
        assert_eq!(r.spans[0].style.size, Size::Scale(2.0));
        assert_eq!(r.spans[1].style.size, Size::Px(40.0));
        assert_eq!(r.spans[2].style.wave, Some(0.12));
        assert_eq!(r.spans[3].style.shake, Some(0.1));
        assert_eq!(r.spans[4].style.speed, 0.5);
    }

    #[test]
    fn ruby_pauses_and_escapes() {
        let r = parse("{ruby=かんじ}漢字{/ruby}を{w=0.5}読む {{x}}").unwrap();
        assert_eq!(r.text, "漢字を読む {x}");
        assert_eq!(r.ruby, vec![Ruby { base: 0.."漢字".len(), text: "かんじ".into() }]);
        assert_eq!(r.pauses, vec![("漢字を".len(), 0.5)]);
    }

    #[test]
    fn values_that_break_a_text_show_as_typed() {
        let fill = |parts: &[(&str, bool)]| {
            let parts: Vec<_> = parts.iter().map(|(p, value)| (p.to_string(), *value)).collect();
            super::fill(&parts)
        };
        let shown = |s: &str| parse(s).unwrap().text;
        // What a player may type as a name.
        for typed in ["A{b", "{b}Sam", "Sam{/b}", "{", "{oops}", "a } b {"] {
            let line = fill(&[("{i}I am ", false), (typed, true), (".{/i}", false)]);
            assert_eq!(shown(&line), format!("I am {typed}."), "{line}");
            assert_eq!(shown(&fill(&[(typed, true)])), typed);
        }
        // Tags in a value work, also over several values, next to a value that is broken.
        assert_eq!(fill(&[("[", false), ("{b}x{/b}", true)]), "[{b}x{/b}");
        assert_eq!(fill(&[("{b}", true), ("x", false), ("{/b}", true)]), "{b}x{/b}");
        assert_eq!(fill(&[("{b}x{/b}", true), (" ", false), ("A{b", true)]), "{b}x{/b} A{{b");
        // A mistake in the text itself stays one.
        assert_eq!(fill(&[("{b}x ", false), ("{i}y{/i}", true)]), "{b}x {i}y{/i}");
    }

    #[test]
    fn errors_are_specific() {
        let err = |s: &str| parse(s).unwrap_err();
        assert!(err("{blink}x{/blink}").message.contains("unknown tag `{blink}`"));
        assert_eq!(err("ab{b}c").offset, 2);
        assert!(err("ab{b}c").message.contains("never closed"));
        assert!(err("{b}x{/i}").message.contains("does not match"));
        assert!(err("x{/b}").message.contains("closes nothing"));
        assert!(err("{color=pink}x{/color}").message.contains("not a color"));
        assert!(err("{size=big}x{/size}").message.contains("not a valid number"));
        assert!(err("{w}").message.contains("needs a value"));
        assert!(err("oops {").message.contains("unclosed"));
        assert!(err("{ruby=a}{ruby=b}x{/ruby}{/ruby}").message.contains("nested"));
        // Only these could be right with more text around them.
        assert!(["ab{b}c", "x{/b}", "{b}x{/i}"].iter().all(|s| err(s).unpaired));
        assert!(["{w}", "{blink}x{/blink}", "oops {"].iter().all(|s| !err(s).unpaired));
    }
}
