//! `kulisa check`: compiles a game's stories, language files and Luau without running it, and
//! reads the tags in the story's texts, so editors and scripts can show every error with its file,
//! line and column.

use std::path::Path;

use kulisa_platform::Assets;
use kulisa_story::{Chunk, ChunkKind, Diagnostic, Diagnostics, Loc, compile_translated, parse_language};

/// What a check found.
pub struct Report {
    /// Story files compiled.
    pub stories: usize,
    /// Language files read.
    pub languages: usize,
    /// Every error, in file order. Paths are relative to the game, with `/`.
    pub errors: Vec<Diagnostic>,
}

/// Game files with `extension`, as (path relative to the game, source), sorted. Files that are
/// not UTF-8 text, which the runtime refuses too, are errors.
pub fn game_sources(game: &Path, extension: &str) -> Result<Vec<(String, String)>, Diagnostics> {
    let assets = Assets::dir(game);
    let mut out = Vec::new();
    let mut errors = Vec::new();
    for file in assets.list("") {
        if Path::new(&file).extension().is_some_and(|x| x == extension) {
            match assets.read_string(&file) {
                Ok(src) => out.push((file, src)),
                Err(e) => errors.push(Diagnostic::new(Loc { file, line: 1, col: 1 }, e, "")),
            }
        }
    }
    if errors.is_empty() { Ok(out) } else { Err(Diagnostics(errors)) }
}

/// Compiles every `.kulisa` file in `game` with the language files in `lang/`, as the runtime
/// does when the story starts, then the story's Luau and every `.luau` file, and looks for mistakes
/// in the `{tags}` of its texts. A broken language file is reported and left out of the compile.
pub fn check(game: &Path) -> Report {
    let mut errors = Vec::new();
    let mut read = |extension| {
        game_sources(game, extension).unwrap_or_else(|e| {
            errors.extend(e.0);
            Vec::new()
        })
    };
    let (mut lang_files, stories, scripts) = (read("txt"), read("kulisa"), read("luau"));
    lang_files.retain(|(file, _)| file.starts_with("lang/"));
    let mut languages = Vec::new();
    for (file, src) in &lang_files {
        match parse_language(file, src) {
            Ok(l) => languages.push(l),
            Err(e) => errors.extend(e.0),
        }
    }
    // A script is one block of code that starts at its first line.
    let whole =
        |(file, source)| Chunk { id: 0, kind: ChunkKind::Stmt, source, loc: Loc { file, line: 1, col: 1 } };
    let mut found = Vec::new();
    let mut code: Vec<Chunk> = scripts.into_iter().map(whole).collect();
    if !stories.is_empty() {
        let refs: Vec<(&str, &str)> = stories.iter().map(|(p, s)| (p.as_str(), s.as_str())).collect();
        match compile_translated(&refs, &languages) {
            Ok(program) => {
                let scripts: Vec<&str> = code.iter().map(|c| c.source.as_str()).collect();
                found = program.tag_errors(Some(&scripts));
                code.extend(program.chunks);
            }
            Err(e) => errors.extend(e.0),
        }
    }
    found.extend(luau_errors(&code));
    let read = |file: &str| Assets::dir(game).read_string(file).ok();
    errors.extend(Diagnostics(found).with_lines(read).0);
    errors.sort_by(|a, b| (&a.loc.file, a.loc.line, a.loc.col).cmp(&(&b.loc.file, b.loc.line, b.loc.col)));
    Report { stories: stories.len(), languages: lang_files.len(), errors }
}

/// Compiles Luau without running it.
fn luau_errors(code: &[Chunk]) -> Vec<Diagnostic> {
    let lua = mlua::Lua::new();
    let error = |chunk: &Chunk| {
        let e = lua.load(chunk.luau()).set_name(chunk.name()).into_function().err()?;
        Some(chunk.syntax_error(&match e {
            mlua::Error::SyntaxError { message, .. } => message,
            e => e.to_string(),
        }))
    };
    code.iter().filter_map(error).collect()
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
    use std::fs;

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
        assert_eq!(found[2], "story/b.kulisa:2:15");
        assert!(found[0].starts_with("lang/ja.txt:2:"), "{found:?}");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn finds_mistakes_in_luau() {
        let story = "label start:\n    $ gold = 1 +\n    lua:\n        if x then\n            y = = 2\n        end\n    if x >>> 1:\n        \"no\"\n";
        let main = "local a = 1\n\nif a then\n    b = = 2\nend\n";
        let dir = game(
            "luau",
            &[
                ("main.luau", main),
                ("ui/ok.luau", "\u{feff}return 1"),
                ("dist/x.luau", "= ="),
                ("s.kulisa", story),
            ],
        );
        let r = check(&dir);
        let found: Vec<String> =
            r.errors.iter().map(|d| format!("{}:{}:{}", d.loc.file, d.loc.line, d.loc.col)).collect();
        assert_eq!(found, ["main.luau:4:5", "s.kulisa:2:7", "s.kulisa:5:13", "s.kulisa:7:8"]);
        assert!(r.errors.iter().all(|e| e.message.starts_with("Luau: ")), "{:?}", r.errors);
        let shown = r.errors[1].to_string();
        assert!(shown.ends_with("\n  |\n2 |     $ gold = 1 +\n  |       ^"), "{shown}");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn finds_broken_tags_in_texts() {
        let story = "label start:\n    \"Hi {b}you.\"\n    \"{ring=2}Hm.\"\n    $ gold = 1 +\n";
        let script = "return function(text) return (text:gsub('{ring=(%d)}', '')) end\n";
        let dir = game(
            "tags",
            &[("main.luau", script), ("s.kulisa", story), ("lang/ja.txt", "Hi {b}you.\n= {i}Yo\n")],
        );
        let r = check(&dir);
        let shown: Vec<String> = r.errors.iter().map(|d| d.to_string()).collect();
        assert_eq!(shown.len(), 3, "{shown:?}");
        assert_eq!(
            shown[..2],
            [
                "lang/ja.txt:2:1: error: `{i}` is never closed with `{/i}`\n  |\n2 | = {i}Yo\n  | ^",
                "s.kulisa:2:9: error: `{b}` is never closed with `{/b}`\n  |\n2 |     \"Hi {b}you.\"\n  |         ^",
            ]
        );
        assert!(shown[2].contains("s.kulisa:4"), "{}", shown[2]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_that_is_not_utf8_is_an_error() {
        let dir = game("encoding", &[("main.luau", "")]);
        fs::write(dir.join("s.kulisa"), b"label start:\n    \"Caf\xe9.\"\n").unwrap();
        let r = check(&dir);
        assert_eq!(r.errors.len(), 1, "{:?}", r.errors);
        assert_eq!(r.errors[0].loc.file, "s.kulisa");
        assert!(r.errors[0].message.contains("not UTF-8 text"), "{:?}", r.errors);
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
