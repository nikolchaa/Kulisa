//! `kulisa check`: compiles a game's stories and language files without running it, so
//! editors and scripts can show every error with its file, line and column.

use std::fs;
use std::path::Path;

use kulisa_story::{Diagnostic, compile_translated, parse_language};

/// What a check found.
pub struct Report {
    /// Story files compiled.
    pub stories: usize,
    /// Language files read.
    pub languages: usize,
    /// Every error, in file order. Paths are relative to the game, with `/`.
    pub errors: Vec<Diagnostic>,
}

/// Game files with `extension`, as (path relative to the game, source), sorted. Skips what the
/// runtime skips (`dist/`, hidden and backup files; see [`kulisa_platform::is_game_file`]).
pub fn game_sources(game: &Path, extension: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut stack = vec![game.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let p = e.path();
            let Ok(rel) = p.strip_prefix(game) else { continue };
            let rel = rel.to_string_lossy().replace('\\', "/");
            if !kulisa_platform::is_game_file(&rel) {
                continue;
            }
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == extension)
                && let Ok(src) = fs::read_to_string(&p)
            {
                out.push((rel, src));
            }
        }
    }
    out.sort();
    out
}

/// Compiles every `.kulisa` file in `game` with the language files in `lang/`, as the runtime
/// does when the story starts. A broken language file is reported and left out of the compile.
pub fn check(game: &Path) -> Report {
    let mut errors = Vec::new();
    let mut languages = Vec::new();
    let lang_files: Vec<_> =
        game_sources(game, "txt").into_iter().filter(|(p, _)| p.starts_with("lang/")).collect();
    for (path, src) in &lang_files {
        match parse_language(path, src) {
            Ok(l) => languages.push(l),
            Err(e) => errors.extend(e.0),
        }
    }
    let stories = game_sources(game, "kulisa");
    if !stories.is_empty() {
        let refs: Vec<(&str, &str)> = stories.iter().map(|(p, s)| (p.as_str(), s.as_str())).collect();
        if let Err(e) = compile_translated(&refs, &languages) {
            errors.extend(e.0);
        }
    }
    errors.sort_by(|a, b| (&a.loc.file, a.loc.line, a.loc.col).cmp(&(&b.loc.file, b.loc.line, b.loc.col)));
    Report { stories: stories.len(), languages: lang_files.len(), errors }
}

/// A JSON string literal.
fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

impl Report {
    /// The report as one line of JSON: `{"stories":N,"languages":N,"errors":[{"file","line",
    /// "col","message"}]}`. Lines and columns are 1-based; columns count characters.
    pub fn to_json(&self) -> String {
        let errors: Vec<String> = self
            .errors
            .iter()
            .map(|d| {
                format!(
                    "{{\"file\":{},\"line\":{},\"col\":{},\"message\":{}}}",
                    json_str(&d.loc.file),
                    d.loc.line,
                    d.loc.col,
                    json_str(&d.message)
                )
            })
            .collect();
        format!(
            "{{\"stories\":{},\"languages\":{},\"errors\":[{}]}}",
            self.stories,
            self.languages,
            errors.join(",")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(name: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("kulisa-check-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for (path, src) in files {
            let p = dir.join(path);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, src).unwrap();
        }
        dir
    }

    #[test]
    fn reports_every_error_with_its_place() {
        let dir = game(
            "errors",
            &[
                ("main.luau", ""),
                (
                    "story/a.kulisa",
                    "label start:\n    jump cafe_tak\n    \"Hi.\"\n\nlabel cafe_talk:\n    pass\n",
                ),
                ("story/b.kulisa", "label b:\n    mila Hello\n"),
                ("lang/ja.txt", "Hi.\n= Yo [unclosed\n"),
                ("dist/web/old.kulisa", "this is not checked"),
                (".hidden/x.kulisa", "nor this"),
            ],
        );
        let r = check(&dir);
        assert_eq!((r.stories, r.languages), (2, 1));
        let found: Vec<String> =
            r.errors.iter().map(|d| format!("{}:{}:{}", d.loc.file, d.loc.line, d.loc.col)).collect();
        assert_eq!(found.len(), 3, "{found:?}");
        assert_eq!(found[1], "story/a.kulisa:2:10");
        assert!(r.errors[1].message.contains("did you mean `cafe_talk`"));
        assert_eq!(found[2], "story/b.kulisa:2:10");
        assert!(found[0].starts_with("lang/ja.txt:2:"), "{found:?}");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_clean_game_and_one_without_stories() {
        let dir = game("clean", &[("main.luau", ""), ("story/s.kulisa", "label start:\n    \"Hi.\"\n")]);
        let r = check(&dir);
        assert_eq!((r.stories, r.errors.len()), (1, 0));
        assert_eq!(r.to_json(), "{\"stories\":1,\"languages\":0,\"errors\":[]}");
        fs::remove_dir_all(&dir).unwrap();
        let dir = game("none", &[("main.luau", "")]);
        assert_eq!((check(&dir).stories, check(&dir).errors.len()), (0, 0));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn json_escapes_messages() {
        let d = Diagnostic::new(
            kulisa_story::Loc { file: "story/ä.kulisa".into(), line: 3, col: 7 },
            "expected `:` after \"x\" \\ here\n\u{1}",
            "",
        );
        let r = Report { stories: 1, languages: 0, errors: vec![d] };
        assert_eq!(
            r.to_json(),
            "{\"stories\":1,\"languages\":0,\"errors\":[{\"file\":\"story/ä.kulisa\",\"line\":3,\"col\":7,\
             \"message\":\"expected `:` after \\\"x\\\" \\\\ here\\n\\u0001\"}]}"
        );
    }
}
