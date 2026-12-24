//! Finds mistakes in the `{tags}` of a story's texts without running it. The runtime reads the
//! tags of a line when the line shows; `kulisa check` and development runs know them earlier.

use kulisa_core::markup;

use crate::{Diagnostic, Loc, Program};

/// A text with `{tags}`, as written.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Tagged {
    pub text: String,
    pub loc: Loc,
    /// The text is a string that starts at `loc`, so a column in it can be found.
    pub quoted: bool,
}

/// Splits `text` at its `[expressions]` (marked `true`): each part with its place in `text`.
/// `[[` is a bracket.
pub(crate) fn split(text: &str) -> Result<Vec<(usize, &str, bool)>, &'static str> {
    let mut parts = Vec::new();
    let mut at = 0;
    while let Some(i) = text[at..].find('[').map(|i| at + i) {
        if text[i + 1..].starts_with('[') {
            parts.push((at, &text[at..=i], false));
            at = i + 2;
            continue;
        }
        parts.push((at, &text[at..i], false));
        // The matching `]`, so indexing like `[bag[2]]` works.
        let mut depth = 0;
        let end = text[i..].char_indices().find_map(|(j, c)| {
            depth += (c == '[') as i32 - (c == ']') as i32;
            (depth == 0).then_some(i + j)
        });
        let Some(end) = end else {
            return Err(
                "`[` starts an interpolation that is never closed with `]` (write `[[` for a literal bracket)",
            );
        };
        parts.push((i, text[i + 1..end].trim(), true));
        at = end + 1;
    }
    parts.push((at, &text[at..], false));
    Ok(parts)
}

/// A text with a value that fits in place of each `[expression]`.
#[derive(Default)]
struct Sample {
    text: String,
    /// Where each byte of `text` comes from.
    from: Vec<usize>,
    /// A value shows in the text, so it may have tags of its own.
    filled: bool,
}

impl Sample {
    fn push(&mut self, s: &str, from: usize) {
        self.text.push_str(s);
        self.from.resize(self.text.len(), from);
    }

    /// None when only the running story can tell what the tags are, as in `{[tag]}`.
    fn new(text: &str) -> Option<Sample> {
        let mut out = Sample::default();
        // The `{` of the tag being read, and whether its value is there already.
        let mut tag: Option<usize> = None;
        let mut given = false;
        for (at, part, value) in split(text).ok()? {
            match tag {
                None if value => {
                    out.push("x", at);
                    out.filled = true;
                    continue;
                }
                Some(open) if value => {
                    let equals = open + out.text[open..].find('=')?;
                    let fits = if out.text[open + 1..equals].trim() == "color" { "#fff" } else { "1" };
                    out.text.truncate(equals + 1);
                    out.push(fits, at);
                    given = true;
                    continue;
                }
                _ => {}
            }
            for (i, c) in part.char_indices() {
                match (c, tag) {
                    // `{{` is a brace.
                    ('{', Some(open)) if open + 1 == out.text.len() => tag = None,
                    ('{', None) => tag = Some(out.text.len()),
                    ('}', _) => (tag, given) = (None, false),
                    _ => {}
                }
                if !given {
                    out.push(c.encode_utf8(&mut [0; 4]), at + i);
                }
            }
        }
        Some(out)
    }
}

/// What Luau that looks for any tag has, like `"{(%w+)}"` or `"{" .. name`. Other code hardly ever
/// has these.
const PATTERNS: &[&str] = &["{%", "{.", "{(%", "{(.", "{([", "{[%", "{[^", "%b{", "\"{\"", "'{'"];

/// The strings in a line of Luau, and what is between them.
fn strings(line: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find(['"', '\'', '`']) {
        let quote = rest.as_bytes()[start];
        parts.push(&rest[..start]);
        rest = &rest[start + 1..];
        let mut escaped = false;
        let end = rest.bytes().position(|b| {
            let ends = b == quote && !escaped;
            escaped = b == b'\\' && !escaped;
            ends
        });
        parts.push(&rest[..end.unwrap_or(rest.len())]);
        rest = end.map_or("", |end| &rest[end + 1..]);
    }
    parts.push(rest);
    parts
}

/// Whether `code` has a string with only the other half of `tag`, `b` or `/b`. One with both
/// halves is complete by itself.
fn has_other_half(code: &str, tag: &str) -> bool {
    let name = tag.trim_start_matches('/');
    let (opening, with_value) = (format!("{{{name}}}"), format!("{{{name}="));
    let closing = format!("{{/{name}}}");
    let has = |s: &str| {
        let open = s.matches(&opening).count() + s.matches(&with_value).count();
        let closed = s.matches(&closing).count();
        if tag == name { closed > open } else { open > closed }
    };
    code.lines().filter(|line| line.contains('{')).any(|line| strings(line).into_iter().any(has))
}

/// The place in `text` and the message of its first mistake. What the game's `code` may put right
/// before the text shows is none, nor what it might when it is not known.
fn mistake(text: &str, code: Option<&[&str]>) -> Option<(usize, String)> {
    let sample = Sample::new(text)?;
    let e = markup::parse(&sample.text).err()?;
    let tag = sample.text[e.offset + 1..].split('}').next().unwrap_or_default();
    let name = tag.split('=').next().unwrap_or_default().trim();
    let in_code = |fits: &dyn Fn(&str) -> bool| code.is_none_or(|code| code.iter().any(|c| fits(c)));
    let put_right = if e.unpaired {
        // The other half may be in a value: `{b}[name]`, where the name ends with `{/b}`.
        sample.filled && in_code(&|code| has_other_half(code, name))
    } else {
        // Scripts may have tags of their own and take them out of the text: `{sound=door}`.
        let own = if markup::TAGS.contains(&name) { format!("{{{tag}}}") } else { format!("{{{name}") };
        in_code(&|code| code.contains(&own) || PATTERNS.iter().any(|p| code.contains(p)))
    };
    (!put_right).then(|| (sample.from[e.offset], e.message))
}

impl Program {
    /// The mistakes in the `{tags}` of the story's texts and translations. What the game's other
    /// Luau (`scripts`) may put right is left out; without it, whatever Luau could put right is.
    pub fn tag_errors(&self, scripts: Option<&[&str]>) -> Vec<Diagnostic> {
        let own = self.chunks.iter().map(|c| c.source.as_str());
        let code: Option<Vec<&str>> = scripts.map(|s| own.chain(s.iter().copied()).collect());
        let error = |t: &Tagged| {
            let (at, message) = mistake(&t.text, code.as_deref())?;
            let mut loc = t.loc.clone();
            if t.quoted {
                // After the quote. Escaped characters take two places in the story.
                let wide = |c| if matches!(c, '"' | '\\' | '\n' | '\t') { 2 } else { 1 };
                loc.col += 1 + t.text[..at].chars().map(wide).sum::<usize>();
            }
            Some(Diagnostic::new(loc, message, ""))
        };
        let mut errors: Vec<Diagnostic> = self.tagged.iter().filter_map(error).collect();
        errors
            .sort_by(|a, b| (&a.loc.file, a.loc.line, a.loc.col).cmp(&(&b.loc.file, b.loc.line, b.loc.col)));
        errors
    }
}

#[cfg(test)]
mod tests {
    use crate::{Diagnostic, compile, compile_translated, parse_language};

    /// `line:column: message` of each mistake in `body`, the lines of a label.
    fn mistakes(body: &str, scripts: &str) -> Vec<String> {
        let story = format!("define kitty = Character(\"Kitty\")\nlabel start:\n{body}");
        let program = compile(&[("s.kulisa", &story)]).unwrap_or_else(|e| panic!("{e}"));
        shown(&program.tag_errors(Some(&[scripts])))
    }

    fn shown(errors: &[Diagnostic]) -> Vec<String> {
        errors.iter().map(|e| format!("{}:{}: {}", e.loc.line, e.loc.col, e.message)).collect()
    }

    #[test]
    fn finds_mistakes_in_every_text() {
        let body = r##"    kitty "Hi {b}there."
    "A \"quote\" {i}here{/b}."
    menu:
        "{bold}Well?"
        "{color=pink}Yes{/color}":
            "Fine. {w}"
        "No" if gold > 1:
            if gold:
                "{size=2}Oh"
    input name "Your {name}?"
    "{b}Good{/b}, {{b} and }}."
"##;
        assert_eq!(
            mistakes(body, ""),
            [
                "3:15: `{b}` is never closed with `{/b}`",
                "4:25: `{/b}` does not match the open `{i}`",
                "6:10: unknown tag `{bold}` (known: b, i, color, size, font, wave, shake, speed, ruby, w)",
                "7:10: `pink` is not a color; use `#rgb`, `#rrggbb` or `#rrggbbaa`",
                "8:20: `{w}` needs a value, e.g. `{w=1.5}`",
                "11:18: `{size}` is never closed with `{/size}`",
                "12:22: unknown tag `{name}` (known: b, i, color, size, font, wave, shake, speed, ruby, w)",
            ]
        );
    }

    #[test]
    fn values_fit_wherever_they_are() {
        // Whatever these values are, the tags around them are right.
        let fine = r##"    "{color=[c]}[name]{/color} {color=#[hex]ff}x{/color}{w=[t]}{size=[n]px}x{/size}"
    "{font=[f]}x{/font}{wave=[a]}x{/wave}{shake=[a]}x{/shake}{speed=[s]}x{/speed}{ruby=[r]}x{/ruby}"
    "{b}[bag[2]]{/b} [[{i}x{/i}] {{[name]}} [names[{1}]]"
    "{[tag]}x{/[tag]} {[tag]"
"##;
        assert_eq!(mistakes(fine, ""), [""; 0]);
        let broken = "    \"[names[2]] {b}[name]!\"\n    \"{[tag]}\"\n    \"{colour=[c]}x{/colour}\"\n";
        assert_eq!(
            mistakes(broken, "")[..1],
            ["3:17: `{b}` is never closed with `{/b}`"],
            "a column counts what the story has"
        );
        assert!(mistakes(broken, "")[1].starts_with("5:6: unknown tag `{colour}`"));
    }

    #[test]
    fn scripts_may_put_tags_right() {
        // The other half is in a value.
        let halves = "    \"{b}[name] is here.\"\n    \"[red]Stop!{/color}\"\n";
        assert_eq!(mistakes(halves, "").len(), 2);
        assert_eq!(mistakes(halves, "name = 'Mia{/b}'").len(), 1);
        assert_eq!(mistakes(halves, "name = 'Mia{/b}' red = '{color=#f00}'"), [""; 0]);
        assert_eq!(mistakes(halves, "red, bold, plain = '{color=#f00}', \"{b}\", \"{/b}\""), [""; 0]);
        // A string with both halves brings none.
        let whole =
            "title = '{b}Mia\\'s {color=#f00}room{/color}{/b}'\nlabel(`\\{b}{concat(words, \" \")}\\{/b}`)";
        assert_eq!(mistakes(halves, whole).len(), 2);
        // Without a value nothing can.
        assert_eq!(mistakes("    \"{b}Mia is here.\"\n", "name = 'Mia{/b}'").len(), 1);
        // Tags of the game's own.
        let own = "    \"{sound=door}Hi.{w}\"\n";
        assert_eq!(mistakes(own, "").len(), 1);
        assert_eq!(mistakes(own, "text:gsub('{sound=(.-)}', play)"), [""; 0]);
        for any in ["'{(%w+)=?(.-)}'", "'{.-}'", "\"{\" .. name", "'{[%a_]+=door}'"] {
            assert_eq!(mistakes(own, &format!("text:gsub({any}, tag)")), [""; 0], "{any}");
        }
        assert_eq!(mistakes(own, "local t = {['sound'] = {}, { 1 }}").len(), 1);
        assert_eq!(mistakes("    \"Hi.{w}\"\n", "text:find('{w}')"), [""; 0]);
        // Code in the story counts too.
        assert_eq!(mistakes("    $ red = \"{color=#f00}\"\n    \"[red]Stop!{/color}\"\n", ""), [""; 0]);
    }

    #[test]
    fn finds_mistakes_in_translations() {
        let story = "define kitty = Character(\"Kitty\")\nlabel start:\n    kitty \"Hi {b}you{/b}.\"\n    \"[name]!\"\n";
        // Interface texts may be no markup, and have no `[values]`.
        let ja = "@kitty\nHi {b}you{/b}.\n= {b}Yo.\n[name]!\n= {i}[name]{/i}!\nSave {i}now{/i}\n= {i}Now [1]\nDay {n}\n= {n} Tag {\nStart\n= Los\n";
        let language = parse_language("lang/ja.txt", ja).unwrap();
        let program = compile_translated(&[("s.kulisa", story)], &[language]).unwrap();
        let errors = program.tag_errors(Some(&[]));
        assert_eq!(
            shown(&errors),
            ["3:1: `{b}` is never closed with `{/b}`", "7:1: `{i}` is never closed with `{/i}`"]
        );
        assert!(errors.iter().all(|e| e.loc.file == "lang/ja.txt"));
    }

    #[test]
    fn shows_with_the_other_errors_of_a_story() {
        let errors =
            compile(&[("s.kulisa", "label start:\n    \"{b}Hi.\"\n    jump nowhere\n")]).unwrap_err();
        let errors = errors.to_string();
        assert!(errors.contains("unknown label `nowhere`"), "{errors}");
        assert!(
            errors.ends_with(
                "s.kulisa:2:6: error: `{b}` is never closed with `{/b}`\n  |\n2 |     \"{b}Hi.\"\n  |      ^"
            ),
            "{errors}"
        );
    }
}
