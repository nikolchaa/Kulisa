# classic-vn

A Ren'Py-style visual novel interface, built only with the public Kulisa API
([reference](https://nikolchaa.github.io/Kulisa/api/)). Start a game from it with `kulisa new`, then make it yours.

```
kulisa new "My Game" --template classic-vn
cd "My Game"
kulisa run              # live reload: save a file and the game picks it up
kulisa run --web        # the same in the browser
kulisa build android    # or windows, linux, macos, web, ios
```

Title, save id, version and display shape are in `kulisa.toml`. A square `icon.png` next to it becomes
the app icon.

Coming from Ren'Py? `kulisa import path/to/project` makes a game on this template from a Ren'Py
project's scripts, art and sounds, and lists what it could not convert in `IMPORT.md`.

## What is in it

- **Text box and name box** (`ui/say.luau`), typewriter speed from Preferences, a
  click-to-continue arrow. Laid out in the design area, so lines keep a readable length on
  ultrawide screens.
- **Choices** (`ui/choice.luau`); choices picked in an earlier playthrough are dimmed.
- **Quick menu** (`ui/quick.luau`): Back, History, Skip, Auto, Save, Q.Save, Q.Load, Prefs.
- **Theme** (`game/theme.luau`): another look for the text box, names, choices, quick menu and
  click-to-continue mark (images, fonts, colors, positions in the game's pixels). Empty, the
  template's own look shows; `kulisa import` fills it from a Ren'Py game's `gui.rpy` and screens.
- **Game menu** (`ui/game_menu.luau`): save and load with thumbnails (pages 1-9, auto and
  quick saves), preferences, history. **Main menu** (`ui/main_menu.luau`).
- **Dialogs and overlays** (`ui/overlays.luau`): confirm, notifications, script errors, and a
  "turn your device" hint on the web when the orientation cannot be locked.
- **Transitions** for `with` (`game/config.luau`, `shaders/`): fade, dissolve, wipes and a
  swirl computed in the shader; mode 4 of `shaders/wipe.wgsl` dissolves along any grayscale image
  you give a transition as `mask` (example in `game/config.luau`). `move`, `moveinleft`,
  `moveoutright` and the softer `ease`, `easeinleft` and so on slide characters; `hpunch` and
  `vpunch` shake the picture.

## Ren'Py behaviour

- **Skip**: Tab or the quick menu toggles it; Ctrl skips while held. It skips only text seen
  before (in any session) unless "Skip unseen text" is on, and stops at choices unless "After
  choices" is on. Transitions are instant while skipping.
- **Auto**: A or the quick menu; waits a little longer for longer lines.
- **Back** (rollback): wheel up, Page Up, the quick menu, or on touch screens a tap on the
  rollback side chosen in Preferences. Wheel down and Page Down roll forward. Rolling back to
  a menu lets you choose again. `config.rollback = false` turns it off; a story can stop
  rollback past a point with `$ kulisa.story.block_rollback()`.
- **Window auto**: the text box hides for `scene` (back after the transition) and for a menu
  without a caption. Lines wait for transitions, and so does the next transition.
- **Keyboard and gamepad only**: arrow keys or the d-pad/left stick move through menus and
  choices, Enter or A picks (screens opt in with `nav = true`; modal screens always do). In the
  story: A advances, B or Start opens the game menu, X toggles auto, Y opens the history, LB
  rolls back, RB toggles skip (hold RT to skip), Back/Select hides the interface. In the game
  menu LB and RB change section and B closes it; Page Up/Down and the right stick scroll the
  history.
- Hide the interface with H or a middle click; open the game menu with Escape, a right
  click, a long press or Android's back button. Swipe down for the history.

## Accessibility

Preferences has text size and a solid text box. Self-voicing (V) reads lines, choices and the
focused button aloud (`game/voice.luau`). `define alt = Character(nil, { alt = true })` gives you
lines only self-voicing players hear, to describe what is on screen.

## Tilt parallax

On phones and tablets, tilting the device moves the camera a little; backgrounds follow it by
half as much as characters, so scenes gain depth (`game/tilt.luau`). It works however the
device is held: the neutral pose follows the player's hands, so only movement counts. Players turn it off in Preferences (Accessibility);
`config.tilt` sets how far it moves (`pixels`), how much backgrounds follow (`background`), the
tilt for the full move (`degrees`) and how fast the neutral pose follows (`recenter`). With it
on, backgrounds cover a little more than the screen so their edges never show. Desktops have no
motion sensors, so nothing changes there.

## Movement

`show kitty at left` puts her at a place from `config.positions`: a number is where the middle of
her is, and a table says more, so `{ align_x = 1, align_y = 0 }` is the top right corner. Steps
below the `show` move her from there:

```kulisa
show kitty happy at left:
    pos_x 0.4 over 1.5 in_out_sine, scale 1.2 over 1.5
```

She stays where they end, also with a new look, in saves and after Back. Backgrounds have places
of their own (`config.background_positions`): `scene bg kitchen at left:` with the step
`at right over 20` pans over a wide picture. They are scaled to cover the screen, unless
`config.background_scale` gives a size of their own. All of this is in `game/moves.luau`.

## Images

`scene bg kitchen` shows `images/bg kitchen.png`, `show kitty happy at left` shows
`images/kitty happy.png` (the first word is the tag; showing `kitty neutral` replaces it).
Layered characters are a folder (`images/kitty/base.png`, `images/kitty/face/happy.png`); each
layer keeps its look until a `show` changes it, and `config.looks` lets one look stand for
several. `config.sheets` plays sprite sheets, and `config.frames` several images one after
another; see the comments in `game/stage.luau` and `game/config.luau`.
Characters stand on the bottom edge; `config.sprite_scale` sets their size per tag. Crop
character images to the character (one rectangle for all of a character's images, so changing
expression keeps the framing). A missing image shows the longest start of its name that exists
(`bg park night` -> `bg park`), or else a labelled placeholder. `show kitty at left` shows
`images/kitty.png`, and without one she keeps the look she has. Speakers get a side image (a
portrait by the text box, in the looks their lines give them) from `images/side <tag>.png` or
`config.side_images`. The main menu's scene is `config.menu_background`.

An `input` line in the story shows its question in the text box and a field above it, ready to
type in; Enter answers (`ui/prompt.luau`, `config.input_length`).

The sample story stars two cats: Kitty, a white kitten, and Fluffy, an older ragdoll, in the
kitchen and the playroom. Replace the story, the images and the colours (`config.colors`) with
yours.
Inter is under the SIL Open Font License (`fonts/Inter-OFL.txt`).
