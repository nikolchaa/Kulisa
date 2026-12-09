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
| `show x:` with an ATL block lost the show | Tutorial (73) | the image shows; the block is reported |
| Transitions the game defines (`define fadehold = Fade(...)`) were unknown to the template | Learn to Code RPG, Tutorial | mapped by class: `Fade` to `fade`, the rest to `dissolve` |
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
| One note per use of the same dropped transition, position or missing sound (15,000 notes) | Katawa Shoujo | repeats are counted per file in one note (4,075 notes) |

A third change brought over the screen players see first. `screen main_menu()` and the
screens it uses become `ui/main_menu.luau` (boxes, frames, images, text and buttons, with
the literal values of their styles) unless the menu is Ren'Py's stock layout, which the
template's already matches. The SDK games keep the template's menu; their imports are the
same as before. Learn to Code RPG's row of sticky-note buttons stands where Ren'Py draws it
(compared at 1280x720 with a screenshot of the original), and Start, load, settings and quit
work. Its About and Bonus buttons open the preferences, which the report says, as it says
that underlining on hover was dropped.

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
  for a name. What the lessons demonstrate (screens, ATL, NVL, the director) is what doesn't
  convert.
- **Katawa Shoujo: Re-Engineered** compiles (36 story files, 32,000 lines of dialogue) and
  plays its dialogue with names, but without pictures or music: it registers every background
  and sprite in Python (`renpy.image` in a loop over `bgs/` and `sprites/`) and names its music
  with its own `ks_music()` helper, neither of which the import runs. Moving the files to
  `images/` under Ren'Py's names (`bgs/op_snowywoods.jpg` as `images/bg op_snowywoods.jpg`)
  brings them back. It replaces Ren'Py's standard screens with its own, so it keeps the
  template's look. Three jumps to labels it keeps inside the route `if` are left out (noted).
- **renpy-template** matches Ren'Py in a screenshot pair: text box, name, dialogue font, icon
  quick menu and click-to-continue mark come from its `gui.rpy` and screens. Only its parallax
  background (ATL) stays still.
- **EasyRenPyGui** and **renpy-rhythm** compile and play their few lines; they are mostly
  screens and Python (a custom GUI, a rhythm game), which the report lists.

## What still doesn't convert, and how often

Counts are from the `IMPORT.md` reports of all seven games, imported again on 9 December 2026
with the importer as it is now (statements, not lines; a note that stands for several uses
counts each). Q is The Question, Tut the Tutorial, LtC Learn to Code RPG, KS Katawa Shoujo:
Re-Engineered, RT renpy-template, ERG EasyRenPyGui, RR renpy-rhythm.

| Gap | Q | Tut | LtC | KS | RT | ERG | RR |
|---|---:|---:|---:|---:|---:|---:|---:|
| Screens left out | 23 | 40 | 49 | 24 | 23 | 25 | 26 |
| `call` / `show` / `hide screen` | 0 | 103 | 43 | 80 | 1 | 0 | 1 |
| ATL: `transform` blocks | 2 | 14 | 6 | 32 | 5 | 3 | 2 |
| ATL: animated `image`s | 0 | 10 | 9 | 68 | 1 | 0 | 0 |
| ATL: blocks after `show x:` | 0 | 73 | 0 | 1,287 | 2 | 0 | 0 |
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
| Positions other than left/center/right | 0 | 29 | 0 | 914 | 1 | 0 | 0 |
| Transitions approximated | 0 | 74 | 145 | 9,294 | 0 | 0 | 0 |
| Text tags dropped (`{a}`, `{vspace}`, custom tags) | 0 | 22 | 20 | 343 | 1 | 0 | 0 |
| Notes in `IMPORT.md` | 37 | 540 | 520 | 4,075 | 58 | 64 | 48 |

Since the first count, `layeredimage`, `persistent`, `renpy.input` and Opus went to zero
(the fixes above); Learn to Code RPG lost two screens to the converted main menu. The one
`renpy.input` left is ERG's `renpy.input(...).strip().lower()`, a method chain. Katawa
Shoujo's numbers are mostly a few things used thousands of times: 8,509 of its transitions
are one per-layer dissolve (`{ 'master': dissolve }`, played as a whole-screen dissolve),
721 of its `$` lines are `renpy.music.set_volume`, its extra positions are its own
(`tworight`, `twoleft`, `bgright`, `bgleft`: 831 uses), and 307 of its text tags are
`{vspace}`.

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
5. **ATL** is everywhere in the Tutorial, which demonstrates it, rare in the smaller games, and
   constant in Katawa Shoujo: 1,287 `show x:` blocks, nearly all of them placing a sprite
   (`center`, `xpos`, its own `tworight`) or easing it there.
6. **A handful of Ren'Py calls used everywhere**: Katawa Shoujo's 744 Ren'Py-API `$` lines are
   721 `renpy.music.set_volume` and a few others. Converting that one call (to the template's
   music volume) would clear almost all of them.

Smaller differences found on the way:

- Ren'Py's `show annika -blush` takes an attribute off. On a say line (`annika -blush "..."`)
  Kulisa does the same; on a `show` line the import still drops the `-blush`.
- An empty answer to `input` is `""`, which Luau counts as true (Python as false), so
  `if not player_name:` never fires; the import does not rewrite it.

## Benchmarks against Ren'Py

### Method

Same machine, same games, one after the other, nothing else running:

- **Machine**: Windows 11 Pro (build 26300), Intel Core i7-13620H, 64 GB, Intel UHD Graphics
  (integrated; the only GPU Windows reported), 1920x1200 display at 165 Hz.
- **Engines**: Ren'Py 8.6.2 from the SDK (OpenGL renderer, which it picked), against
  `kulisa-player` built with `cargo build --release` at the commit that adds this page
  (Vulkan, which it picked; quality tier set to `high` so it renders at full size).
- **Window**: 1280x720 for both (Kulisa's default for these games; Ren'Py's set with
  `config.physical_width`/`physical_height`, since Learn to Code RPG is 1920x1080).
- **Sound off**: Ren'Py with `SDL_AUDIODRIVER=dummy` (audio decodes, no device); Kulisa with
  its master volume at 0.
- **Measured from outside**, the same way for both: a small program launches the game and
  polls its window with `PrintWindow` every 10 ms. *Window* is when the window first exists;
  *ready* is when it first shows what it still shows 20 seconds later (the settled main
  menu). Memory is the process's private bytes and working set at that point; idle CPU is
  the CPU time used over the next 10 seconds, as a share of one core. Six runs per game and
  engine; the first is reported apart and the table gives the median of the other five.
- **Play**: a script added to each game (a `.luau` for Kulisa, an `.rpy` for Ren'Py) waits two
  seconds on the main menu, starts the game, skips at 50 ms a line with unseen text included,
  takes the first choice of every menu, and records the time between frames until the
  ending; outside, the same program samples memory and CPU time every 250 ms. Ren'Py only
  draws when something changes, so its script also shows a one-pixel displayable that asks
  for a redraw every frame, as Kulisa then drew every frame (it now skips unchanged ones; a
  rerun is below). Both run with vsync, so a frame takes at least 6.06 ms at 165 Hz; what
  differs is how often frames run late. Five runs each.

The scripts were kept outside the repository with the games. To repeat this: import the
games, add the bench scripts, then run the startup and play modes for each engine.

### Results

Startup (median of five warm runs):

| | Window | Ready | Private memory | Working set | Idle CPU |
|---|---:|---:|---:|---:|---:|
| The Question, Kulisa | 0.13 s | **0.46 s** | 263 MB | 308 MB | 19% |
| The Question, Ren'Py | 2.96 s | **3.71 s** | 173 MB | 384 MB | 8% |
| Tutorial, Kulisa | 0.09 s | **0.40 s** | 265 MB | 310 MB | 17% |
| Tutorial, Ren'Py | 2.49 s | **3.33 s** | 169 MB | 380 MB | 8% |
| Learn to Code RPG, Kulisa | 0.07 s | 0.28 s | 270 MB | 315 MB | 20% |
| Learn to Code RPG, Ren'Py | 1.51 s | (see below) | 186 MB | 407 MB | 7 to 62% |

Kulisa's idle CPU here is from before it skipped unchanged frames; it is now 5 to 6% (below).

Playing The Question from the main menu to the good ending (55 lines, 2 choices; median of
five runs):

| | Wall time | CPU time | Peak private | Peak working set | Frame p50 | p95 | p99 | Worst |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Kulisa | 6.66 s | **1.95 s** | 330 MB | 375 MB | 6.04 ms | **6.97 ms** | 14.4 ms | **46 ms** |
| Ren'Py | 7.81 s | **5.52 s** | 245 MB | 461 MB | 6.08 ms | **11.4 ms** | 16.6 ms | **94 ms** |

Rerun on Kulisa after it began skipping unchanged frames (five runs): 1.73 s of CPU, frames
at p50 6.04 ms, p95 6.93 ms, p99 15.1 ms, worst 38 ms (the median run), and 669 frames in
4.09 s, so the frames it does draw keep pace with the display.

First runs: the first launch of a freshly built Kulisa player took 4.3 s to its window (the
program, its files and the driver's caches were all cold); afterwards its first run of each
game was within the warm range. Ren'Py's first run of each copy compiles the scripts (the
bench file in the SDK games, every script in Learn to Code RPG, whose repository has no
`.rpyc` files): 4.4 s and 5.1 s to the window.

### What the numbers say, and don't

- **Startup**: Kulisa shows its menu about 8 times sooner: under half a second against
  three to four. Ren'Py starts Python and runs the game's init code before it opens a window.
- **CPU while playing**: Kulisa used a third of Ren'Py's CPU time for the same skip-through,
  and ran late frames less often (p95 7.0 ms against 11.4 ms, the worst frame half as long).
  Ren'Py's numbers are with a redraw forced every frame, which is not how it normally runs.
- **CPU while idle**: Kulisa used about twice Ren'Py's idle CPU (17 to 20% of a core against
  7 to 9%), because it drew every frame at the display's rate (165 Hz here) even when
  nothing moved. It now skips frames that would look like the one on screen (see the
  decision log in `docs/DESIGN.md`). Measured the same way afterwards (3 to 8 runs per game),
  the idle main menu takes **5%** (The Question, median of 8 runs from 3.4 to 7.7%), **5%**
  (Tutorial, 4.1 to 5.6%) and **6%** (Learn to Code RPG, 3.8 to 6.6%): below Ren'Py's.
  Ready times stayed at 0.22 to 0.58 s.
- **Memory**: Kulisa has more private memory (263 to 330 MB against 170 to 245 MB). Most of it
  is the Vulkan driver's, which reserves a fixed amount per device, and it barely changes
  between a 2,500-line and a 19,000-line game. Its working set is smaller (308 against
  384 MB at the menu, 375 against 461 MB while playing). On OpenGL (`WGPU_BACKEND=gl`) Kulisa
  used 68 MB private, but four times the CPU, so the default stays.
- **Not like for like**: when measured, the imported games showed the template's main menu,
  not the game's (Learn to Code RPG's Ren'Py menu is animated, which is why its "ready" never
  settles and its idle CPU varies). Kulisa played no music in The Question (Opus, which plays
  now) and showed placeholders for Learn to Code RPG's layered sprites, so it loaded less. Ren'Py also runs each game's screens
  and Python. Only The Question's play run is close to the same work; the other numbers are
  startup and memory with these caveats.
- **One machine**, an integrated GPU, Windows only.
