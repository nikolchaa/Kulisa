# Kulisa for VS Code

Write [Kulisa](https://github.com/nikolchaa/Kulisa) stories in VS Code. Kulisa is an open-source
visual novel and narrative game engine; its writers use `.kulisa` story files and its programmers
use Luau.

## Features

- **Highlighting** for `.kulisa` files: labels, characters, dialogue with its `{markup}` and
  `[interpolation]`, the stage (`scene`, `show`, `hide`, `with`) and movement on it, sound, menus and transforms.
  Luau inside `$` lines, `lua:` blocks, conditions and `define`/`default` values is highlighted as
  Luau. Unknown text tags and bad escapes are marked.
- **Editing**: `#` comments, bracket and quote pairs, indentation after a line ending in `:`,
  folding by indentation, and spaces instead of tabs (tabs are an error in story files).
- **Snippets**: `label`, `character`, `say`, `menu`, `choice`, `if`, `ifelse`, `scene`, `show`,
  `move`, `music`, `sound`, `jump`, `call`, `transform`, `lua` and more.
- **Errors as you save**: every save of a story, script, language file or `kulisa.toml` runs
  `kulisa check`, and every error in the game shows in Problems with its line and column.
- **Navigation**: labels, defines, defaults and transforms in the Outline and in
  **Go to Symbol in Workspace** (Ctrl+T); **Go to Definition** (F12) on `jump` and `call`
  targets, characters and transform names.
- **Run**: **Kulisa: Run Game (Live Reload)** (also the ▶ button in the editor title) runs
  `kulisa run` in a terminal. Saved changes to stories, scripts and art show up in the running game.
- `.luau` files open as Luau. For Luau highlighting and IntelliSense, also install a Luau
  extension such as Luau Language Server.

A game is the nearest folder up from a file that holds a `main.luau`.

## Requirements

The `kulisa` program, on your PATH or set in `kulisa.path`. Install it as the
[Kulisa docs](https://nikolchaa.github.io/Kulisa/start/install/) describe. Errors in the editor
need a `kulisa` that has the `check` command (0.2.0 or newer).

## Settings

| Setting | Default | |
|---|---|---|
| `kulisa.path` | `kulisa` | The `kulisa` program. |
| `kulisa.checkOnSave` | `true` | Run `kulisa check` on save. |

## Commands

- **Kulisa: Run Game (Live Reload)**
- **Kulisa: Check Story**

## What is not checked

`kulisa check` compiles the story, the scripts and the language files, and reads the tags in texts; an
older Kulisa checks less. What only running the code shows, like a misspelled function or option,
appears in the game's error view.

## License

MIT
