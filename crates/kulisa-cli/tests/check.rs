//! `kulisa check`: the command's output contract, and every shipped game checking clean.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn kulisa(args: &[&str]) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_kulisa")).args(args).output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn json_output_and_exit_status() {
    let dir = std::env::temp_dir().join(format!("kulisa-check-cli-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("story")).unwrap();
    fs::write(dir.join("main.luau"), "").unwrap();
    fs::write(dir.join("story/intro.kulisa"), "label start:\n    jump nowhere\n").unwrap();
    let game = dir.to_str().unwrap();

    let (ok, stdout, _) = kulisa(&["check", game, "--json"]);
    assert!(!ok, "errors make the command fail");
    assert_eq!(
        stdout.trim(),
        "{\"stories\":1,\"languages\":0,\"errors\":[{\"file\":\"story/intro.kulisa\",\"line\":2,\"col\":10,\
         \"message\":\"unknown label `nowhere`\"}]}"
    );
    let (_, stdout, stderr) = kulisa(&["check", game]);
    assert!(stdout.contains("story/intro.kulisa:2:10: error: unknown label `nowhere`"), "{stdout}");
    assert!(stderr.contains("1 error in"), "{stderr}");

    fs::write(dir.join("story/intro.kulisa"), "label start:\n    \"Fixed.\"\n").unwrap();
    let (ok, stdout, _) = kulisa(&["check", "--json", game]);
    assert!(ok);
    assert_eq!(stdout.trim(), "{\"stories\":1,\"languages\":0,\"errors\":[]}");
    let (ok, stdout, _) = kulisa(&["check", game]);
    assert!(ok && stdout.contains("1 story files, 0 language files, no errors."), "{stdout}");
    fs::remove_dir_all(dir).unwrap();

    let (ok, _, stderr) = kulisa(&["check", repo().join("docs").to_str().unwrap()]);
    assert!(!ok && stderr.contains("not a Kulisa game"), "{stderr}");
}

/// `kulisa translate` lists the buttons and labels of the templates, and no colors.
#[test]
fn templates_mark_their_texts_for_translators() {
    let shows_text: Vec<String> = ["style", "theme"]
        .iter()
        .flat_map(|module| ["label", "button", "heading", "bold"].map(|f| format!("{module}.{f}(\"")))
        .collect();
    for e in fs::read_dir(repo().join("templates")).unwrap().flatten() {
        if !e.path().join("main.luau").is_file() {
            continue;
        }
        for (file, src) in kulisa_cli::check::game_sources(&e.path(), "luau").unwrap() {
            for s in kulisa_story::script_strings(&file, &src) {
                assert!(!s.text.starts_with('#'), "{}: `{}` is no text", s.place, s.text);
            }
            for (i, line) in src.lines().enumerate() {
                let bare = shows_text.iter().any(|call| line.contains(call));
                assert!(!bare, "{file}:{}: needs `t` or `mark`: {}", i + 1, line.trim());
            }
        }
    }
}

#[test]
fn every_template_and_demo_checks_clean() {
    for group in ["templates", "demos"] {
        for e in fs::read_dir(repo().join(group)).unwrap().flatten() {
            if !e.path().join("main.luau").is_file() {
                continue;
            }
            let report = kulisa_cli::check::check(&e.path());
            assert!(
                report.errors.is_empty(),
                "{}:\n{}",
                e.path().display(),
                kulisa_story::Diagnostics(report.errors)
            );
        }
    }
}
