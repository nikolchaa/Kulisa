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

## How they play now

All three import, compile and start in the real window on Windows (the benchmarks below).
Played headless (every line advanced, choices picked by a seeded random number), and The
Question also played through in the window:

- **The Question** plays start to finish on every path (both good-ending routes and the bad
  ending), with its backgrounds and sprites in place at Ren'Py's 1280x720. Its only music is
  Opus, which Kulisa can't play, so it is silent.
- **Learn to Code RPG** plays from the coding interview prologue through the whole story to the
  developer ending: six seeded runs reached it in 765 to 893 lines and 36 to 72 choices, with
  no runtime errors. Backgrounds, music and sounds work. Character sprites are gray
  placeholders (they are `layeredimage`s chosen by Python), the player's name is empty
  (`renpy.input` is not converted), and its quizzes, phone, to-do list and rhythm minigame are
  screens and Python, so those scenes play only their dialogue.
- **The Tutorial** shows its introduction and closing lines from `start`; its menu of lessons
  is a screen, so the import cannot reach the lessons that way. Started at each lesson's label
  instead, all 26 lessons play their dialogue without script errors (one silent sound effect is
  Opus). What the lessons demonstrate (screens, ATL, NVL, the director) is what doesn't
  convert.

## What still doesn't convert, and how often

Counts are from the `IMPORT.md` reports of the three games (statements, not lines).

| Gap | The Question | Tutorial | Learn to Code RPG |
|---|---:|---:|---:|
| Screens defined | 23 | 40 | 51 |
| `call` / `show` / `hide screen` | 0 | 103 | 43 |
| ATL: `transform` blocks | 2 | 14 | 6 |
| ATL: animated `image`s | 0 | 10 | 9 |
| ATL: blocks after `show x:` | 0 | 73 | 0 |
| `while` loops | 0 | 0 | 13 |
| `layeredimage` | 0 | 0 | 16 |
| Python blocks (`init python`, `python:`) | 3 | 15 | 37 |
| `$` lines not converted | 0 | 14 | 228 |
| of which: methods (`todo_list.add_todo(...)`) | 0 | 0 | 143 |
| of which: the game's Python functions | 0 | 6 | 38 |
| of which: Ren'Py's API (`renpy.*`, `_return`) | 0 | 7 | 38 |
| of which: indexing | 0 | 0 | 6 |
| Conditions skipped (`in`, indexing, Ren'Py API, left-out names) | 0 | 3 | 28 (15 of them `in`) |
| `renpy.input` | 0 | 0 | 4 |
| Opus audio files | 1 | 1 | 0 |
| Positions other than left/center/right | 0 | 29 | 0 |
| Transitions approximated | 0 | 74 | 145 |
| Text tags dropped (`{a}`, `{u}`, custom tags) | 0 | 58 | 44 |

What a port needs most, judging by these games:

1. **Screens** are in every game, and the generated ones (`screens.rpy`) are what the template
   already replaces. The rest are game-specific interfaces; there is no general conversion.
2. **Python methods on the game's own objects** dominate Learn to Code RPG (143 of 228 lines).
   They need the classes ported to Luau first; converting the calls alone would not help.
3. **`layeredimage`** is the most visible gap: a game whose characters are layered shows
   placeholders. Simple ones (`always` plus groups of attributes) map onto the template's
   layer folders.
4. **`in`** (15 conditions) and **`renpy.input`** (4) are small and common.
5. **ATL** is everywhere in the Tutorial, which demonstrates it, and rare in the games.
6. **Opus**, the format the Ren'Py SDK uses, does not play: the SDK games lose their music.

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
  for a redraw every frame, as Kulisa draws every frame anyway. Both run with vsync, so a
  frame takes at least 6.06 ms at 165 Hz; what differs is how often frames run late. Five
  runs each.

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

Playing The Question from the main menu to the good ending (55 lines, 2 choices; median of
five runs):

| | Wall time | CPU time | Peak private | Peak working set | Frame p50 | p95 | p99 | Worst |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Kulisa | 6.66 s | **1.95 s** | 330 MB | 375 MB | 6.04 ms | **6.97 ms** | 14.4 ms | **46 ms** |
| Ren'Py | 7.81 s | **5.52 s** | 245 MB | 461 MB | 6.08 ms | **11.4 ms** | 16.6 ms | **94 ms** |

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
- **CPU while idle**: Kulisa uses about twice Ren'Py's idle CPU (17 to 20% of a core against
  7 to 9%), because it draws every frame at the display's rate (165 Hz here) even when
  nothing moves. Ren'Py stops drawing. This costs battery on laptops and phones, and is the
  clearest thing to fix.
- **Memory**: Kulisa has more private memory (263 to 330 MB against 170 to 245 MB). Most of it
  is the Vulkan driver's, which reserves a fixed amount per device, and it barely changes
  between a 2,500-line and a 19,000-line game. Its working set is smaller (308 against
  384 MB at the menu, 375 against 461 MB while playing). On OpenGL (`WGPU_BACKEND=gl`) Kulisa
  used 68 MB private, but four times the CPU, so the default stays.
- **Not like for like**: the imported games show the template's main menu, not the game's
  (Learn to Code RPG's Ren'Py menu is animated, which is why its "ready" never settles and its
  idle CPU varies). Kulisa plays no music in The Question (Opus) and shows placeholders for
  Learn to Code RPG's layered sprites, so it loads less. Ren'Py also runs each game's screens
  and Python. Only The Question's play run is close to the same work; the other numbers are
  startup and memory with these caveats.
- **One machine**, an integrated GPU, Windows only.
