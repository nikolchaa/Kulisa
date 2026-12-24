//! Diagnostics: file, line, column and a plain-English message, rendered with the
//! offending line and a caret.

use std::fmt;

/// A position in a story file. Lines and columns are 1-based; columns count characters.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Loc {
    pub file: String,
    pub line: usize,
    pub col: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub loc: Loc,
    pub message: String,
    /// The source line, for the caret display.
    pub line_text: String,
}

impl Diagnostic {
    pub fn new(loc: Loc, message: impl Into<String>, line_text: &str) -> Self {
        Self { loc, message: message.into(), line_text: line_text.to_string() }
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Loc { file, line, col } = &self.loc;
        writeln!(f, "{file}:{line}:{col}: error: {}", self.message)?;
        let gutter = line.to_string().len();
        writeln!(f, "{:gutter$} |", "")?;
        writeln!(f, "{line} | {}", self.line_text)?;
        write!(f, "{:gutter$} | {}^", "", " ".repeat(col.saturating_sub(1)))
    }
}

impl std::error::Error for Diagnostic {}

/// Several diagnostics, printed one after another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostics(pub Vec<Diagnostic>);

impl Diagnostics {
    /// Shows each error's whole line, from `read` (a file's text). An error in Luau code only
    /// has that code, without what stands before it on the line.
    pub fn with_lines(mut self, read: impl Fn(&str) -> Option<String>) -> Self {
        for d in &mut self.0 {
            let text = read(&d.loc.file).unwrap_or_default();
            if let Some(line) = text.lines().nth(d.loc.line - 1) {
                let indent = line.chars().take_while(|c| *c == ' ').count();
                d.loc.col = d.loc.col.max(indent + 1);
                d.line_text = line.to_string();
            }
        }
        self
    }
}

impl fmt::Display for Diagnostics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, d) in self.0.iter().enumerate() {
            if i > 0 {
                writeln!(f, "\n")?;
            }
            write!(f, "{d}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Diagnostics {}

/// How many edits turn `a` into `b`: a letter added, removed, changed or swapped with the next.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut d = vec![vec![0; b.len() + 1]; a.len() + 1];
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            if i == 0 || j == 0 {
                d[i][j] = i + j;
                continue;
            }
            let changed = d[i - 1][j - 1] + (a[i - 1] != b[j - 1]) as usize;
            d[i][j] = changed.min(d[i - 1][j] + 1).min(d[i][j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[a.len()][b.len()]
}

/// The candidate that `name` most likely misspells, for "did you mean". Short names must be
/// closer to it: `text` is not a mistake for `tint`.
pub fn suggest<'a>(name: &str, candidates: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let len = name.chars().count();
    let most = if len < 5 { 1 } else { 2.max(len / 4) };
    candidates
        .map(|c| (distance(name, c), c))
        .filter(|(d, _)| *d > 0 && *d <= most && *d < len)
        .min()
        .map(|(_, c)| c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_with_caret() {
        let d = Diagnostic::new(
            Loc { file: "intro.kulisa".into(), line: 12, col: 10 },
            "unknown label `cafe_tak`; did you mean `cafe_talk`?",
            "    jump cafe_tak",
        );
        let text = d.to_string();
        assert_eq!(
            text,
            "intro.kulisa:12:10: error: unknown label `cafe_tak`; did you mean `cafe_talk`?\n   |\n12 |     jump cafe_tak\n   |          ^"
        );
    }

    #[test]
    fn shows_the_line_of_the_file() {
        let at = |file: &str, line, col| Loc { file: file.into(), line, col };
        let errors = Diagnostics(vec![
            Diagnostic::new(at("a.kulisa", 2, 7), "Luau: no", "x = = 1"),
            // Deeper in a block than its first line, whose column the error has.
            Diagnostic::new(at("a.kulisa", 5, 9), "Luau: no", "    y ="),
            Diagnostic::new(at("gone.kulisa", 1, 1), "Luau: no", "z ="),
        ]);
        let src = "label start:\n    $ x = = 1\n    lua:\n        if a then\n            y =\n        end\n";
        let errors = errors.with_lines(|f| (f == "a.kulisa").then(|| src.to_string()));
        let shown: Vec<_> = errors.0.iter().map(|d| (d.loc.col, d.line_text.as_str())).collect();
        assert_eq!(shown, [(7, "    $ x = = 1"), (13, "            y ="), (1, "z =")]);
    }

    #[test]
    fn suggests_close_names() {
        let names = ["cafe_talk", "lost_route", "start"];
        assert_eq!(suggest("cafe_tak", names.iter().copied()), Some("cafe_talk"));
        assert_eq!(suggest("strat", names.iter().copied()), Some("start"));
        assert_eq!(suggest("zzz", names.iter().copied()), None);

        let names = ["color", "tint", "on_click", "x", "id"];
        let of = |name| suggest(name, names.iter().copied());
        assert_eq!(of("colour"), Some("color"));
        assert_eq!(of("tnit"), Some("tint"), "swapped letters are one mistake");
        assert_eq!(of("onClick"), Some("on_click"));
        assert_eq!((of("text"), of("w"), of("kind")), (None, None, None), "short names must be close");
    }
}
