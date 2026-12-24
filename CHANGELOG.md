# Changelog

What is new in each version of Kulisa, the newest first. The downloads are under
[Releases](https://github.com/nikolchaa/Kulisa/releases).

Kulisa is young, so a new version can change something your game uses. Such lines start with **Check your game**.
What is listed under *Templates* reaches new games only, because every game has its own copy of its template. To
use it in an older game, copy the change from [`templates/`](templates).

## [0.4.0] (2026-12-25)

### Added

- `kulisa run` tells you about names that do nothing: an option that a function does not take, a property that a
  widget does not have, and a misspelled option of a character or setting in `kulisa.toml`. The message has the
  line and what you may have meant. Players never see it.
- Broken tags in the story, like a `{b}` that is never closed, are found before anyone plays: by `kulisa check`, in
  the editor and when `kulisa run` starts the game. They used to show only when the game reached the line. A value
  that does not fit its tag, as in `{color=[mood]}`, still shows then, and now names the line of the story.
- Story: characters and backgrounds move with steps right under their line, like `at right over 2 in_out_sine`
  below `show mila at left:`. `show mila at hop` plays the steps of a `transform`, and she stays where they end. A
  `transform` that only sets values is a place of your own, for `show` and for steps.
  The new page [Movement](https://nikolchaa.github.io/Kulisa/story/movement/) shows all of it, and [which files to
  copy](https://nikolchaa.github.io/Kulisa/story/movement/#when-nothing-moves) into a game you have already.
- Story: `show bg station night` changes the background and keeps the characters, when the scene began with `bg`.
- Luau: `kulisa.animate` runs several movements of a step at once, and animates tables of numbers. `kulisa.ease`
  gives you the curves for movements of your own.
- Ren'Py import: animations come along. The blocks below `show` and `scene`, `transform`s, places like `truecenter`,
  pictures made of several images, and the transitions that move, shake or follow an image all become Kulisa's.
  [Coming from Ren'Py](https://nikolchaa.github.io/Kulisa/guides/renpy/#animations) shows how, and what is left out.

### Changed

- **Check your game** if the first word after `scene` is also the first word of a `show`, `hide` or `animate`: these
  lines are about the background now. `show` used to put its picture in front of the characters.
- **Check your game**: `kulisa build` and `kulisa pack` stop at a broken tag, too. A tag of your own, which a script
  takes out of the text, is fine as long as the script has its name in it, like `"{sound=(%w+)}"`.
- If you keep values of your own in an option table or a widget, start their names with `_`, or `kulisa run` tells
  you that nothing reads them.

### Fixed

- A transition that the game does not know, as in `show mila with disolve`, could end the game when it stood between
  two others.
- A mistake in the steps of a `transform` shows the line it is in.

### Templates

New games get these. To bring them into a game you have, compare its `game` folder with the template's.

- `classic-vn`: transitions that slide characters in, out and to new places (`moveinleft`, `move`, `easeoutright`)
  or shake the picture (`hpunch`, `vpunch`). `with none` shows what has changed so far at once, so the next
  transition starts from there.
- `classic-vn`: places can be any point of the screen. New ones are `truecenter`, `offscreenleft` and
  `offscreenright`, and backgrounds have places too, to pan over a wide picture.
- `classic-vn`: a transition `blinds`. In your own ones, wipes can repeat across the screen and follow an image from
  its light parts to the dark ones, and a fade can show its color for longer.
- `classic-vn`: several drawings can make one animated picture (`config.frames`), like a character who blinks.
- `classic-vn`: `config.background_scale` shows backgrounds in their own size instead of making them cover the
  screen, and `config.solids` names plain colors for `scene` and `show`, as `black` and `white` always were.
- `classic-vn`: transitions that follow each other play one after another. Only the last one used to show.
- `classic-vn`: a new look no longer starts a running `animate` again, and `show mila at left` without a picture
  called `mila` keeps the look she has.
- `classic-vn`: an `animate` that repeats goes on after loading a save or rolling back. It used to stand still.
- `text-rpg`: the picture follows when `show` changes the background.

## [0.3.2] (2026-12-24)

### Added

- The website explains the whole [Luau API](https://nikolchaa.github.io/Kulisa/api/), with examples to copy, and
  has a guide for [each template](https://nikolchaa.github.io/Kulisa/guides/templates/). There is a page about
  [performance](https://nikolchaa.github.io/Kulisa/performance/), too.
- Story: `show mila -hat` takes a look off again.
- `kulisa check` finds mistakes in Luau as well: in scripts, in `$` lines and in `lua:` blocks. It also reports files
  that are not saved as UTF-8, which it used to skip.

### Changed

- **Check your game** if it uses `kulisa.sensors`: motion is now measured the way the screen is turned. In a
  landscape game on a phone, x and y used to be swapped. If your game swapped them back, take that out.
- `kulisa build` and `kulisa pack` check the game first, and stop when they find an error.
- The `kulisa` command refuses names it has no use for. `kulisa new My First Game`, without quotes around the name,
  used to make a game called *My*.
- Text without a loaded font is an error that says what to do. It used to end the game.

### Fixed

- Luau errors in a story name the line of the story, and a mistake in the steps of `kulisa.animate` names the line of
  your script.
- A name or an answer with a `{` in it, typed by the player, shows as it was typed. It used to break the line, and
  classic-vn showed one letter of the name per line.
- Story: `$ kulisa.story.block_rollback()` works. It used to be an error.
- `kulisa translate` finds `kulisa.t("...")` in `$` lines and `lua:` blocks, too.
- A mistake in a story file no longer breaks the running game: it goes on with the old story until you fix it.
- Files that start with a byte order mark, which some Windows editors write, load as they should.
- Hidden folders are not part of the game. An editor's old copies of a story in one of them used to count as a second
  story.
- Live reload: when you save a picture with another size, the game restarts at the same line, so that everything
  finds its place again.
- Web: text fields take letters with accents, Japanese and Chinese, and pasted text.
- Android: Enter and Tab from a keyboard reach the game.
- Ren'Py import: in conditions, `0`, an empty text and an empty list count as false, as in Python. Comparisons like
  `1 <= x <= 5` are converted.

### Templates

- text-rpg: the menu is no longer in the pictures of saves, and the layout follows the size of the window.
- desktop-os: on phones, the clock no longer covers the sign-in buttons.
- text-rpg and desktop-os: `kulisa translate` lists every button and message, and no longer lists a color.
- classic-vn: the title of the history changes with the language.
- The wallpaper and the sky are drawn without hard edges on every graphics card.

## [0.3.1] (2026-12-10)

This version is about speed. Kulisa now has fewer late frames and uses less of the processor than Ren'Py, in the
[benchmarks](docs/RENPY.md#benchmarks-against-renpy) with the same games.

### Added

- `kulisa.preload` loads pictures in the background, and `kulisa.story.upcoming` says which ones the story will need
  soon.

### Changed

- Large pictures are sent to the graphics card in parts, so that they don't hold up a frame.
- Saving no longer waits for the graphics card.
- On computers, the game starts without waiting for the sound device.
- A screen on which nothing moves needs less of the processor.

### Fixed

- Text that should show at once no longer fades in.

### Templates

- classic-vn loads the pictures of its text box and buttons while the main menu is open, and the pictures of the
  story before they are needed.

## [0.3.0] (2026-12-09)

### Added

- Story: a line can change how its speaker looks. `mila happy "Hi!"` changes it for good, `mila @ happy "Hi!"` only for
  this line.
- Ren'Py import: imported games keep the look of their text box, choices and quick menu. The import also brings over
  looks on lines, side images, layers picked with `attribute_function`, blinking eyes, rooms made of several
  pictures, local labels and transitions on layers. `IMPORT.md` no longer repeats the same note.

### Fixed

- Each menu in a label remembers its own choices.
- A look for one line stays right after loading a save or picking a choice.
- `kulisa` finds its builds when `CARGO_TARGET_DIR` is set.

### Templates

- classic-vn: `game/theme.luau` gives the text box, the choices and the quick menu another look.
- classic-vn: a portrait of the speaker next to the text, called a side image.
- classic-vn: tilting a phone or tablet moves the scene a little. Players can switch it off in the preferences.
- classic-vn: when a picture is missing, the closest one shows. `bg park night` falls back to `bg park`.

## [0.2.0] (2026-12-08)

### Added

- **The launcher**: an app to make, run, check and build games without a terminal. It comes with the `kulisa` tool.
- **The VS Code extension**: colors and snippets for story files, errors when you save, and jumping to labels.
- `kulisa check` finds the errors in a story without running the game.
- Story: `input` asks the player for a text, such as a name.
- Story: `persistent` keeps values for all playthroughs, such as the endings a player has seen.
- Story: the name of a character can contain a variable, `Character("[player_name]")`. A `define` can use another one
  that comes later, and `lua:` blocks at the top level run before all of them.
- Sound: Ogg Opus files.
- Ren'Py import: many more real games. It now brings over layered images, the main menu and its picture,
  `renpy.input`, `persistent`, conditions with `in`, and simple Python blocks.
- Programs that contain the engine can give Luau functions of their own.

### Changed

- **Check your game** if it has menus for the keyboard: Enter, Space and the A button do nothing until the player has
  picked a button with an arrow key or the stick. They used to pick the first one by accident.
- A frame that looks like the last one is not drawn again. That saves a lot of work while the player reads.

### Fixed

- A text field stops taking keys when its screen is hidden.
- A screen in front of everything can leave the keys to the game, with `nav = false`.

### Templates

- classic-vn: a field for `input`, one look that stands for several (`config.looks`), and characters that keep their
  looks from one `show` to the next.

## [0.1.1] (2026-12-07)

Nothing changes for games. The engine uses newer versions of the libraries it is built with, and building it from
source needs Rust 1.89.

## [0.1.0] (2026-11-01)

The first version.

- **Stories** in `.kulisa` files, close to Ren'Py: dialogue, choices, conditions, characters, music and sounds,
  transitions, animation and videos. Players can go back in the story, and saves survive changes to it.
- **Luau** for everything else: sprites, text, layers, sound, screens, shaders, particles, meshes, gamepads, touch and
  sensors.
- **Six platforms**: Windows, Linux, macOS, web, Android and iOS, with signing for the stores, and achievements on
  Steam.
- **The `kulisa` tool**: make a game from a template, run it with live reload, build it, pack it, translate it.
- **Three templates**: classic-vn, desktop-os and text-rpg. **Four demos**: smoke, parallax, interact and pc-unwrap.
- **An importer for Ren'Py games**: `kulisa import`.
- Translations in plain text files, a voice that reads the text aloud, and settings for text size and contrast.

[0.4.0]: https://github.com/nikolchaa/Kulisa/compare/v0.3.2...v0.4.0
[0.3.2]: https://github.com/nikolchaa/Kulisa/compare/v0.3.1...v0.3.2
[0.3.1]: https://github.com/nikolchaa/Kulisa/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/nikolchaa/Kulisa/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/nikolchaa/Kulisa/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/nikolchaa/Kulisa/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/nikolchaa/Kulisa/commits/v0.1.0
