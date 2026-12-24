# Ren'Py games through Kulisa

The Ren'Py importer (`kulisa import`, `crates/kulisa-renpy`) was first tried on a sample we
wrote ourselves. In December 2026 it was run on real Ren'Py games, everything that failed was
fixed or recorded, and the results were benchmarked against Ren'Py on the same machine. This
page is the record: what was tried, what broke, what still doesn't convert and how often, and
how the two engines compare.

No game content is in this repository; the games were downloaded to a scratch folder.

## The games

| Game | Source | License | Size |
|---|---|---|---|
| The Question | Ren'Py 8.6.2 SDK (`the_question/`) | MIT (Ren'Py's license; its art is "under the same terms") | 5 scripts, 2,500 lines (mostly the generated `gui.rpy`/`screens.rpy`), 11 MB |
| The Ren'Py Tutorial | Ren'Py 8.6.2 SDK (`tutorial/`) | MIT, as above | 24 scripts, 9,400 lines, a showcase of nearly every Ren'Py feature |
| Learn to Code RPG | [freeCodeCamp/LearnToCodeRPG](https://github.com/freeCodeCamp/LearnToCodeRPG) | BSD-3-Clause (repository) | 34 scripts, 19,400 lines, 1,000+ quiz questions, layered sprites, minigames, 280 MB |
| Katawa Shoujo: Re-Engineered | [fleetingheart/ksre](https://github.com/fleetingheart/ksre) | MPL-2.0 (code), CC BY-NC-ND 3.0 (assets) | 39 scripts, 126,000 lines, a full commercial-length VN, 2.6 GB |
| renpy-template | [RuolinZheng08/renpy-template](https://github.com/RuolinZheng08/renpy-template) | none stated (tried locally only) | 12 scripts, 3,100 lines, a GUI template with icon buttons, blinking sprites and parallax |
| EasyRenPyGui | [shawna-p/EasyRenPyGui](https://github.com/shawna-p/EasyRenPyGui) | none stated (tried locally only) | 19 scripts, 2,000 lines, a simplified custom GUI |
| renpy-rhythm | [RuolinZheng08/renpy-rhythm](https://github.com/RuolinZheng08/renpy-rhythm) | MIT | 5 scripts, 2,900 lines, a rhythm minigame (mostly Python) |

Line counts leave out translations (`tl/`).

## What broke, and the fixes

Before the fixes, only The Question compiled. The Tutorial and Learn to Code RPG failed to
compile, and once they compiled, failed at startup. Each problem below was fixed in the
importer (or, where it was general, in the engine), with a unit test built from a small
snippet of our own:

| Problem | Seen in | Fix |
|---|---|---|
| A byte order mark made the first line unreadable | Tutorial | stripped |
| A comment at the left edge after `label start:` swallowed the whole label | Tutorial | comments open no block |
| Ren'Py runs on from the end of a label into the next; Kulisa returns, so the Tutorial ended after two lines | Tutorial | a label that ends open gets `jump next_label` |
| `menu name:` is also a label that choices jump back to | Learn to Code RPG (13) | named menus and labels inside a label's body become labels |
| A creator-defined statement (`example:`) hid 287 blocks of ordinary script | Tutorial | blocks of statements a game defines itself are converted as if the line were not there |
| `$ f(name=x)` was taken for an assignment | Learn to Code RPG | `=` only counts outside brackets |
| Calls to the game's Python (`PlayerStats()`, `Fade(...)`, `_p(...)`) became Luau calls to nothing, which stopped the game at startup | Learn to Code RPG, Tutorial | calls are converted only for known builtins (`_p` is text, `set()` is `{}`); the rest are reported |
| `define`s and `default`s, `$` lines and conditions that read a field of something left out (`calendar.date`, `{ [WORK] = ... }`, `#trivia_questions`) failed when reached | Learn to Code RPG | a final pass comments them out with a note, repeatedly, until nothing reads a missing name |
| Constants set in `init python:` (`WORK = 'work'`, `npc = annika`) | Learn to Code RPG | top-level assignments of plain names become `define`s |
| Speakers whose `define` could not be converted, or set in Python, failed to compile | both | a generated `define` in `story/speakers.kulisa`, with a note |
| `Character(kind=e)` had no name | Tutorial | `kind=` gives the name |
| `define menu = nvl_menu` used a Kulisa keyword | Tutorial | left out with a note |
| `[quiz.true]` and `[missing text?]` in dialogue were invalid Luau, which stopped the game at startup | Learn to Code RPG | interpolations are converted (`quiz["true"]`); what can't be is shown as plain text |
| `_return` and other `_` names are Ren'Py's own | Tutorial | reported |
| `<to 2.0>audio/ring.wav` (partial playback) | Learn to Code RPG (16) | the whole file plays, with a note |
| `show x:` with an ATL block lost the show | Tutorial (73) | the image shows (and since the fourth change below, the block plays) |
| Transitions the game defines (`define fadehold = Fade(...)`) were unknown to the template | Learn to Code RPG, Tutorial | mapped by class: `Fade` to `fade`, the rest to `dissolve` (the fourth change keeps each one as it is) |
| `define eslow = Character(kind=e)` ran before `define e` (Ren'Py orders them by `init` priority) | Tutorial | **engine**: defines run after the defines they name, in any file |
| `Character("[player_name]")` showed the brackets | Learn to Code RPG | **engine**: character names fill in `[expressions]` when a line shows |
| Space and Enter did not skip a cutscene (its modal screen took them for keyboard navigation), so the video lesson stopped there | Tutorial | **engine**: a modal screen with `nav = false` takes no navigation keys |
| Hundreds of notes, one per style of the generated `screens.rpy` | all | repeated notes are given once, with a count |

A second round then closed the gaps the first one recorded (the next section has the
counts before and after):

| Gap | Seen in | Fix |
|---|---|---|
| The SDK games' music is Ogg Opus, which did not play | The Question, Tutorial | **engine**: Opus plays (a small Ogg reader feeding `opus-rs`) |
| Tapping Space or Enter through lines picked the first choice of a menu, or Start after the ending | all | **engine**: Enter, Space and A no longer start keyboard focus; a direction does, as in Ren'Py |
| `x in c` and `x not in c` (15 conditions) | Learn to Code RPG | become `renpy_in(x, c)`, a helper the import writes into the game; **engine**: top-level `lua:` blocks run before `define`s, so constants can call helpers |
| `layeredimage` characters showed as gray boxes | Learn to Code RPG (16) | `always`, groups (`auto`, `prefix`, `variant`, `multiple`) and attributes become the template's layer folders in Ren'Py's stacking order; `if` layers take the choice that holds for the game's `default` values (the first one when the condition is more than a comparison); an `attribute_function` over a `define`d list of looks becomes `config.looks`; **template**: `config.looks` lets one look stand for several |
| Speakers who only appear as a side image stood in the middle of the stage | Learn to Code RPG (about 980 lines) | **engine**: say lines take looks (`player smile "..."`, `-sweat`, `@` for one line) that change an on-stage speaker in place and are only remembered for one who is not on stage; **template**: side images (`images/side <tag>.png`, or `config.side_images` for a layered character, from `image side x = LayeredImageProxy("x")`) |
| Images made in Python (tinted `night` and `orange` variants) showed as gray boxes | Learn to Code RPG | **template**: the longest existing start of the name shows (`bg living_room night` -> `bg living_room`), untinted |
| `renpy.input` (the player's name) | Learn to Code RPG (4), Tutorial | **engine**: an `input name "Prompt"` statement; the template shows a field that takes typing at once. The answer is text, never code |
| A `python:` block with one line that does not convert was left out whole | Tutorial, Learn to Code RPG | flat blocks convert line by line, like `$` lines |
| A converted line that was not valid Luau showed only when the game ran | (none found) | `kulisa import` compiles every condition, `$` line and `lua:` block and reports Luau errors with the story line |
| The template's main menu art and sample images came along | all | the game's `gui.main_menu_background` is the menu, and the sample images go (those a template's own code shows stay) |
| The text box, names, choices, quick menu and click-to-continue mark kept the template's look | Learn to Code RPG | the styles Ren'Py's screens use (`window`, `namebox`, `say_label`, `say_dialogue`, `choice_*`, `quick_button*`, `gui.*` defines included), `screen quick_menu` (buttons with known actions; icons of a font-icon text tag such as `{icon=name}`) and `screen ctc` become `game/theme.luau`, with their images and fonts; **template**: the theme, and window auto hides the box at menus without a caption |
| Eyes made in Python (`renpy.image(x + "_eyes_blink", DynamicBlink(...))` in a loop) were missing | Learn to Code RPG | a `..._blink` look without an image shows the `..._open` one (also for `auto` groups, which take the looks the `attribute_function` list names) |
| `Composite` / `LiveComposite` rooms were left out (the background went missing) | Learn to Code RPG | the part at (0, 0) stands in for the image; the other parts (decorations the game's state picks) are noted |
| Local labels (`label .scene`, `jump .scene`, `jump chapter.scene`) were flattened and their jumps lost | Katawa Shoujo (224 labels) | they become labels of their own, `chapter_scene`; a label with no block takes in the top-level statements after it, as Ren'Py runs them |
| Jumps to labels Ren'Py keeps inside an `if` or a choice did not compile | Katawa Shoujo (3) | the jump is left out with a note (Kulisa's labels are top level) |
| `Character(kind=nvl, ...)` (a narrator for NVL mode) was left out, so its lines did not compile | Katawa Shoujo | becomes a nameless character; NVL mode shows as the text box |
| A `"""` string spanning lines leaked into the story when its statement was left as a comment | Katawa Shoujo | every line of the comment keeps its `#` |
| Per-layer transitions (`default persistent.charachange = { 'master': dissolve }`, 8,500 uses) were dropped | Katawa Shoujo | the layer's transition is used |
| `if not player_name:` and other conditions on text, numbers and lists took the wrong branch when they were empty or zero, which count as true in Luau | Learn to Code RPG (8 conditions), Tutorial (3) | ask `renpy_true(x)`, a helper written next to `renpy_in`; names only ever set to `True`, `False`, `None` or a comparison stay as they are |
| `1 <= x <= 5` stopped the game, `x == []` was never true, `show annika -blush` kept the blush | (none of the seven; found by trying) | two comparisons; the list's length; **engine**: `show` takes `-look`, as say lines do |
| One note per use of the same dropped transition, position or missing sound (15,000 notes) | Katawa Shoujo | repeats are counted per file in one note (4,075 notes) |

A third change brought over the screen players see first. `screen main_menu()` and the
screens it uses become `ui/main_menu.luau` (boxes, frames, images, text and buttons, with
the literal values of their styles) unless the menu is Ren'Py's stock layout, which the
template's already matches. The SDK games keep the template's menu; their imports are the
same as before. Learn to Code RPG's row of sticky-note buttons stands where Ren'Py draws it
(compared at 1280x720 with a screenshot of the original), and Start, load, settings and quit
work. Its About and Bonus buttons open the preferences, which the report says, as it says
that underlining on hover was dropped.

A fourth change, on 24 December 2026, brought the animations, as soon as stories had
[words for movement](https://nikolchaa.github.io/Kulisa/story/movement/). It was tried on the first
four games, which use Ren'Py's animations (ATL) in 1,360 blocks below a `show`, 943 places other
than left, center and right, and 9,513 transitions that used to become a plain dissolve or fade:

| Ren'Py | Now |
|---|---|
| Blocks below `show x:` and `scene x:`, and `at` with transforms, calls and `Transform(...)` | Steps below the line. The importer plays a block on paper first (`parallel`, counted `repeat`s, transforms in transforms, values it inherits), then writes down what happens when. |
| `transform`s | Keep their names in `story/movement.kulisa`. One that only sets values is a place, so `show x at tworight` stays as it is. |
| A loop next to other movement, like a spinning circle that slides | A `transform` that `animate` plays on top. |
| Positions in pixels, `xanchor`, `xoffset`, `zoom` | Shares of the screen (`pos_x`), `anchor_x`, `x`, `scale`. Pictures keep their own size, as in Ren'Py. |
| `image x:` with several pictures, plain colors | `config.frames` and `config.solids` |
| The game's own `Dissolve`, `Fade`, `ImageDissolve` (with its image), `MoveTransition`, `define.move_transitions`; `moveinleft` and its relatives; `hpunch` and `vpunch` | Keep their names and times in `config.transitions`. |
| `with None` before another transition, which is how Katawa Shoujo's characters come in from the side | `with none` |

What has no counterpart is left out 156 times in the four games, and named in the report: movement
written in Python (64), `crop`, color matrices and sizes (84), and a few loops, circles and
`on hide` blocks. 31 transitions still play as a dissolve (`pixellate`, `zoomin`, `slideleft`), most of
them in the Tutorial's lesson about transitions. 86 movements with an easing of the game's own start
and stop evenly instead.

## How they play now

All seven import and compile; the first three also start in the real window on Windows (the
benchmarks below), and renpy-template was compared with Ren'Py in a screenshot pair.
Played headless (every line advanced, choices picked by a seeded random number), and The
Question also played through in the window:

- **The Question** plays start to finish on every path (both good-ending routes and the bad
  ending), with its backgrounds, sprites, main menu art and Opus music, at Ren'Py's 1280x720.
- **Learn to Code RPG** asks the player's name and plays from the coding interview prologue
  through the whole story to the developer ending: seeded runs reached it in 789 to 893 lines
  and 36 to 72 choices, with no runtime errors. Backgrounds, music and sounds work, and the
  characters stand as their layered sprites (base, eyes, brows, mouth). Their expressions
  (`show annika serious`) are picked by a Python `attribute_function` from lists of plain
  strings (`"serious eyes_blink brows_neutral mouth_frown"`); the import turns those lists and
  the `null` default into `config.looks` lines, so faces show as in Ren'Py. `eyes_blink` is a
  blinking displayable the game registers in a Python loop; the import shows the open eyes
  for it (no blink).
  The quizzes, phone, to-do list and rhythm minigame are screens and Python, so those scenes
  play only their dialogue.
- **The Tutorial** shows its introduction and closing lines from `start`; its menu of lessons
  is a screen, so the import cannot reach the lessons that way. Started at each lesson's label
  instead, all 26 lessons play their dialogue without script errors, and the input lesson asks
  for a name. The lessons about positions, animations and most transitions show what they talk
  about; those about screens, NVL and the director only talk.
- **Katawa Shoujo: Re-Engineered** compiles (36 story files, 32,000 lines of dialogue) and
  plays its dialogue with names, but without pictures or music: it registers every background
  and sprite in Python (`renpy.image` in a loop over `bgs/` and `sprites/`) and names its music
  with its own `ks_music()` helper, neither of which the import runs. Moving the files to
  `images/` under Ren'Py's names (`bgs/op_snowywoods.jpg` as `images/bg op_snowywoods.jpg`)
  brings them back. With its backgrounds and characters there, they stand, slide and pan as the
  script says, and 16 chapters played about 6,400 lines with one kind of script error: its own sound
  channel `ambient` (446 lines) is missing, as Kulisa has only music, sound and voice. It replaces
  Ren'Py's standard screens with its own, so it keeps the template's look. Three jumps to labels it
  keeps inside the route `if` are left out (noted).
- **renpy-template** matches Ren'Py in a screenshot pair: text box, name, dialogue font, icon
  quick menu and click-to-continue mark come from its `gui.rpy` and screens. Its parallax
  background (ATL) stayed still then; the game was not tried again since animations convert.
- **EasyRenPyGui** and **renpy-rhythm** compile and play their few lines; they are mostly
  screens and Python (a custom GUI, a rhythm game), which the report lists.

## What still doesn't convert, and how often

Counts are from the `IMPORT.md` reports of all seven games, imported again on 9 December 2026
with the importer as it is now (statements, not lines; a note that stands for several uses
counts each). The three rows about animations and transitions, and the number of notes, are from
24 December 2026, after the fourth change; the three small games were not imported again for them.
Q is The Question, Tut the Tutorial, LtC Learn to Code RPG, KS Katawa Shoujo: Re-Engineered, RT
renpy-template, ERG EasyRenPyGui, RR renpy-rhythm.

| Gap | Q | Tut | LtC | KS | RT | ERG | RR |
|---|---:|---:|---:|---:|---:|---:|---:|
| Screens left out | 23 | 40 | 49 | 24 | 23 | 25 | 26 |
| `call` / `show` / `hide screen` | 0 | 103 | 43 | 80 | 1 | 0 | 1 |
| Animations: parts left out (Python, `crop`, colors, sizes) | 0 | 34 | 1 | 121 | – | – | – |
| Animations: `image`s left out, as their pictures are made in Python | 0 | 1 | 0 | 5 | – | – | – |
| `while` loops | 0 | 0 | 13 | 1 | 0 | 0 | 1 |
| `layeredimage` left out | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| of the converted, with a Python `attribute_function` | 0 | 0 | 16 | 0 | 1 | 0 | 0 |
| Python blocks (`init python`, `python:`) left out whole | 3 | 12 | 24 | 18 | 8 | 8 | 7 |
| `$` lines not converted (flat `python:` blocks count here) | 0 | 15 | 240 | 780 | 0 | 2 | 6 |
| of which: methods (`todo_list.add_todo(...)`) | 0 | 1 | 144 | 0 | 0 | 0 | 0 |
| of which: the game's Python functions | 0 | 6 | 39 | 36 | 0 | 0 | 2 |
| of which: Ren'Py's API (`renpy.*`, `_return`) | 0 | 7 | 42 | 744 | 0 | 2 | 4 |
| of which: indexing | 0 | 0 | 12 | 0 | 0 | 0 | 0 |
| Conditions skipped (Ren'Py API, indexing, methods) | 0 | 1 | 10 | 296 | 0 | 0 | 0 |
| of which: `persistent.*` (Ren'Py's saved-across-games data) | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `renpy.input` | 0 | 0 | 0 | 0 | 0 | 1 | 0 |
| Labels inside `if` or choice blocks (flattened) | 0 | 0 | 0 | 61 | 0 | 0 | 0 |
| of which: jumped to, so the jump is left out | 0 | 0 | 0 | 3 | 0 | 0 | 0 |
| Opus audio files that do not play | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| Transitions that play as a dissolve | 0 | 23 | 5 | 3 | – | – | – |
| Text tags dropped (`{a}`, `{vspace}`, custom tags) | 0 | 22 | 20 | 343 | 1 | 0 | 0 |
| Notes in `IMPORT.md` | 36 | 475 | 483 | 3,536 | 58 | 64 | 48 |

Since the first count, `layeredimage`, `persistent`, `renpy.input` and Opus went to zero
(the fixes above); Learn to Code RPG lost two screens to the converted main menu. The one
`renpy.input` left is ERG's `renpy.input(...).strip().lower()`, a method chain. The fourth
change took three rows off the table: in the first four games, 54 `transform`s, 87 animated
`image`s and 1,360 blocks below `show`, and 943 places. Katawa Shoujo's numbers are mostly a few
things used many times: 721 of its `$` lines are `renpy.music.set_volume`, and 307 of its text
tags are `{vspace}`. Its 8,509 per-layer dissolves (`{ 'master': dissolve }`) play as a dissolve of
the whole picture.

What a port needs most, judging by these games:

1. **Screens** are in every game, and the generated ones (`screens.rpy`) are what the template
   already replaces. The rest are game-specific interfaces. Of those, only a game's own main
   menu is converted (above).
2. **Python methods on the game's own objects** dominate Learn to Code RPG (144 of 240 lines).
   They need the classes ported to Luau first; converting the calls alone would not help.
3. **`persistent`** (done): 16 conditions in Learn to Code RPG read Ren'Py's data kept across
   playthroughs (achievements, reminders). Stories now have `persistent` too, and all 16
   convert, with the 6 `$` lines that read or set it. The achievements are a Python set filled by
   `persistent.achievements.add(...)`, a method call that stays left out, so those conditions
   read "not unlocked yet". Conditions on `persistent` inside `while` loops, screens and Python
   blocks are left out with them.
4. **Expressions picked in Python** (`attribute_function`): when the function is called with a
   `define`d list of strings whose first words are the image's `null` attributes, the list
   becomes `config.looks`; other functions are left for a person to port as `config.looks`.
5. **Animations** (done): everywhere in the Tutorial, which demonstrates them, rare in the smaller
   games, and constant in Katawa Shoujo, whose 1,287 `show x:` blocks nearly all place a sprite
   (`center`, `xpos`, its own `tworight`) or ease it there. What is left is Python: 63 uses of
   functions that move, tint or time a picture.
6. **A handful of Ren'Py calls used everywhere**: Katawa Shoujo's 744 Ren'Py-API `$` lines are
   721 `renpy.music.set_volume` and a few others. Converting that one call (to the template's
   music volume) would clear almost all of them.

## Benchmarks against Ren'Py

### Method

Same machine, same games, one after the other, nothing else running, measured once on each
GPU:

- **Machine**: Windows 11 Pro (build 26300), Intel Core i7-13620H, 64 GB, 1920x1200 display at
  165 Hz. GPUs: Intel UHD Graphics (integrated) and NVIDIA GeForce RTX 4060 Laptop GPU. For
  the Intel runs the NVIDIA GPU was disabled; for the NVIDIA runs both engines' logs show it
  in use.
- **Engines**: Ren'Py 8.6.2 from the SDK (OpenGL renderer, which it picked), against
  `kulisa-player` built with `cargo build --release` at af92cd9 (Vulkan, which it picked;
  quality tier set to `high` so it renders at full size).
- **Games**: imported with that build, so Kulisa shows each game's main menu as the import
  makes it, plays its music, draws its layered sprites and decodes images ahead of the story
  as classic-vn does.
- **Window**: 1280x720 for both (Kulisa's default for these games; Ren'Py's set with
  `config.physical_width`/`physical_height`, since Learn to Code RPG is 1920x1080).
- **Sound off**: Ren'Py with `SDL_AUDIODRIVER=dummy` (audio decodes, no device); Kulisa with
  its master volume at 0.
- **Measured from outside**, the same way for both: a small program launches the game and
  polls its window with `PrintWindow` every 10 ms. *Window* is when the window first exists;
  *ready* is when it first shows what it still shows 20 seconds later (the settled main
  menu). Memory is the process's private bytes and working set at that point; idle CPU is
  the CPU time used over the next 10 seconds, as a share of one core. Six runs per game,
  engine and GPU; the first is reported apart and the tables give the median of the other
  five.
- **Play**: a script added to each game (a `.luau` for Kulisa, an `.rpy` for Ren'Py) waits two
  seconds on the main menu, starts the game, skips at 50 ms a line with unseen text included,
  takes the first choice of every menu, and records the time between frames until the
  ending; outside, the same program samples memory and CPU time every 250 ms. Ren'Py only
  draws when something changes, so its script also shows a one-pixel displayable that asks
  for a redraw every frame; Kulisa runs a frame every refresh and draws only those that
  change. Both run with vsync, so a frame comes every 6.06 ms at 165 Hz; what differs is how
  often frames run late. Five runs each. Ren'Py's line counter sees 57 lines where Kulisa's
  sees 55; both play the same script.

The scripts were kept outside the repository with the games. To repeat this: import the
games, add the bench scripts, then run the startup and play modes for each engine.

### Results

Startup (median of five warm runs):

| | GPU | Window | Ready | Private memory | Working set | Idle CPU |
|---|---|---:|---:|---:|---:|---:|
| The Question, Kulisa | Intel | 0.06 s | **0.29 s** | 261 MB | 307 MB | **3.8%** |
| The Question, Ren'Py | Intel | 1.22 s | **1.53 s** | 174 MB | 392 MB | **5.3%** |
| The Question, Kulisa | NVIDIA | 0.06 s | **0.81 s** | 430 MB | 182 MB | **4.5%** |
| The Question, Ren'Py | NVIDIA | 2.25 s | **2.65 s** | 478 MB | 238 MB | **5.2%** |
| Tutorial, Kulisa | Intel | 0.08 s | **0.26 s** | 261 MB | 306 MB | **4.1%** |
| Tutorial, Ren'Py | Intel | 1.42 s | **1.72 s** | 170 MB | 388 MB | **6.1%** |
| Tutorial, Kulisa | NVIDIA | 0.07 s | **0.79 s** | 431 MB | 183 MB | **4.1%** |
| Tutorial, Ren'Py | NVIDIA | 2.24 s | **2.71 s** | 468 MB | 244 MB | **5.3%** |
| Learn to Code RPG, Kulisa | Intel | 0.06 s | **0.26 s** | 266 MB | 311 MB | **3.6%** |
| Learn to Code RPG, Ren'Py | Intel | 1.43 s | **2.01 s** | 187 MB | 407 MB | **6.4%** |
| Learn to Code RPG, Kulisa | NVIDIA | 0.06 s | **0.87 s** | 435 MB | 186 MB | **3.1%** |
| Learn to Code RPG, Ren'Py | NVIDIA | 2.44 s | **3.20 s** | 501 MB | 261 MB | **5.0%** |

Idle CPU varies from run to run: 2.5 to 4.8% for Kulisa and 4.2 to 8.1% for Ren'Py across all
games and both GPUs.

Playing The Question from the main menu to the good ending (2 choices; median of five runs):

| | GPU | Wall time | CPU time | Peak private | Peak working set | Frame p50 | p95 | p99 | Worst |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Kulisa | Intel | 6.50 s | **1.33 s** | 331 MB | 377 MB | 6.09 ms | **6.6 ms** | **7.5 ms** | **19 ms** |
| Ren'Py | Intel | 7.62 s | **5.83 s** | 247 MB | 463 MB | 6.09 ms | **12.1 ms** | **18.0 ms** | **103 ms** |
| Kulisa | NVIDIA | 7.40 s | **1.56 s** | 495 MB | 248 MB | 6.05 ms | **6.6 ms** | **7.0 ms** | **14 ms** |
| Ren'Py | NVIDIA | 8.39 s | **5.88 s** | 473 MB | 240 MB | 5.80 ms | **11.3 ms** | **15.9 ms** | **43 ms** |

Over the five runs, Kulisa's p99 was 6.8 to 8.0 ms and its worst frame 11 to 21 ms; Ren'Py's
were 13.2 to 25.1 ms and 24 to 125 ms.

First runs (the run left out of the medians): on Intel, within the warm range for both
(Kulisa 0.24 to 0.26 s ready, Ren'Py 1.49 to 1.97 s). On NVIDIA, Kulisa's first runs took 0.84
to 1.39 s and Ren'Py's 2.21 to 3.07 s: a GPU that has been idle takes a moment to wake.

### What the numbers say, and don't

- **Startup**: Kulisa's window opens within a tenth of a second on both GPUs, and its menu
  is ready 5 to 8 times sooner than Ren'Py's on Intel (about a quarter of a second against
  1.5 to 2.0) and over 3 times sooner on NVIDIA (0.8 to 0.9 s against 2.7 to 3.2). Ren'Py
  starts Python and runs the game's init code before it opens a window. Both engines are
  ready later on the RTX 4060; Kulisa's window opens as fast there, and the extra half second
  is the GPU starting before the first frame.
- **CPU while playing**: Kulisa used about a quarter of Ren'Py's CPU time for the same
  skip-through (1.3 against 5.8 s on Intel, 1.6 against 5.9 s on NVIDIA), and its frames were
  late less often and by less: p99 7.5 against 18.0 ms on Intel and 7.0 against 15.9 ms on
  NVIDIA, the worst frame 19 against 103 ms and 14 against 43 ms. Ren'Py's numbers are with a
  redraw forced every frame, which is not how it normally runs. Ren'Py's p50 on NVIDIA, 5.80
  ms, is shorter than one refresh: its script times frames where Ren'Py renders them, not when
  they reach the screen.
- **What made the difference**: an earlier version of this page (0.3.0) had Kulisa at 2.1 and
  2.7 s of CPU, p99 16 ms and worst frames of 47 ms. Four changes since: images decode on
  worker threads ahead of the story (`kulisa.story.upcoming` and `kulisa.preload`), instead
  of on the frame that shows them (10 to 60 ms for a background); text shown at once no longer
  fades in, which had kept skip mode drawing every frame; saves no longer wait for the GPU to
  return their thumbnail (the autosave at each menu); and frames that draw nothing run from
  their timer without a repaint message, with the monitor's refresh rate kept.
- **CPU while idle**: Kulisa uses 3 to 4.5% of a core on the main menu, Ren'Py 5 to 6.5%.
- **Memory**: on Intel, Kulisa has more private memory (261 to 331 MB against 170 to 247 MB)
  and a smaller working set (306 to 377 MB against 388 to 463 MB). Most of Kulisa's private
  memory is the Vulkan driver's, which reserves a fixed amount per device, and it barely
  changes between a 2,500-line and a 19,000-line game. On NVIDIA both engines' private memory
  roughly doubles from the driver, and Kulisa's is the lower of the two at the menu (430 to
  435 MB against 468 to 501 MB), with a smaller working set too (182 to 186 MB against 238 to
  261 MB). While playing on NVIDIA, Kulisa's peaks are a little higher (495 against 473 MB
  private, 248 against 240 MB working set): it keeps the images it decodes ahead.
- **Not like for like**: Ren'Py also runs each game's screens and Python, which the import
  leaves out, so in the Tutorial and Learn to Code RPG Kulisa does less work at startup.
  The Question and Tutorial use Ren'Py's stock main menu, which the import replaces with the
  template's; Learn to Code RPG shows its own, converted. Only The Question's play run is
  close to the same work; the other numbers are startup and memory with these caveats.
- **One machine**, Windows only.
