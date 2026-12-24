# Changelog

## Unreleased

- The steps below a `show` or `scene` line are highlighted, and the new words in them (Kulisa 0.4).
- Go to Definition works on the transform in `show mila at hop`.
- A `move` snippet.

## 0.2.1

- Saving a `.luau` script checks the game too. With Kulisa 0.3.2 or newer, Problems also lists
  Luau mistakes, in scripts and in the story's `$` lines and `lua:` blocks.
- Looks on dialogue lines are highlighted, like `happy` in `mila happy "Hi!"`.

## 0.2.0

First version, released with Kulisa 0.2.0.

- Highlighting for `.kulisa` story files, with Luau inside `$` lines, `lua:` blocks, conditions and `[interpolation]`.
- Comments, brackets, indentation and folding for `.kulisa`; `.luau` files open as Luau.
- Snippets for labels, characters, dialogue, menus, conditions, the stage, sound, jumps and transforms.
- Errors from `kulisa check` in Problems on every save.
- Outline, Go to Definition and workspace symbols for labels, defines, defaults and transforms.
- **Kulisa: Run Game (Live Reload)** runs `kulisa run` in a terminal.
