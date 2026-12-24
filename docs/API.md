# Kulisa Luau API

A game is a folder (or a `.kpak` packed from one) with a `main.luau` at its root. The
engine runs `main.luau` once at startup; everything else happens in event handlers and
tasks. `demos/smoke` uses most of this page.

Coordinates are design units, y down (see `kulisa.display`). Colors are strings like
`"#ff8800"` or `"#ff880080"`, or `{ r, g, b, a }` in 0..1 (sRGB). Paths are relative to the
game root and use `/`.

Errors are strict: unknown properties, bad values and typos in event names raise errors that
name the problem. Uncaught errors in handlers and tasks are logged and passed to
`kulisa.on("error", fn)`; the game keeps running. Errors no `error` handler takes, and errors at
startup (`kulisa.toml`, `main.luau`), appear in the engine's error view: plain text over the game
in a built-in pixel font, hidden by Esc, Enter, Space or a click. In development runs
(`kulisa run`) every error shows there.

## Game config

`kulisa.toml` at the game's root holds the settings the engine and `kulisa build` need before
any script runs. It is a TOML subset: `[tables]`, `key = value` with strings, numbers, booleans,
arrays and inline tables `{ a = 1 }`, and `#` comments. All of it is optional.

```toml
[game]
id = "cat_tales"         # save folder and app ids: letters, digits, _ and -
title = "Cat Tales"      # window and page title, app name
version = "1.0.0"        # shown to players (versionName, CFBundleShortVersionString)
build = 1                # raise it for every store upload (versionCode, CFBundleVersion)
icon = "icon.png"        # the app icon: a square PNG, 1024x1024 ideally (this is the default)

[display]                # the same keys as kulisa.display{}, applied before main.luau
width = 1920
height = 1080
scale = "expand"
aspect = ["4:3", "21:9"]
orientation = "landscape"  # also locks the Android manifest and the iOS plist
phone = { width = 1080, height = 1920, orientation = "portrait" }

[window]                 # desktop
size = [1280, 720]       # logical pixels; default: 1280 wide in the design's shape
fullscreen = false
background = "#000000"   # the web page behind the canvas

[quality]
tier = "auto"            # or "low", "medium", "high" (see Quality)

[android]
package = "com.example.cattales"   # default dev.kulisa.<id>
keystore = "../keys/upload.jks"    # the release key, relative to the game
key_alias = "upload"               # passwords: KULISA_KEYSTORE_PASSWORD, KULISA_KEY_PASSWORD

[ios]
bundle_id = "com.example.cattales" # default dev.kulisa.<id>
identity = "Apple Distribution: Your Name (TEAMID)"     # App Store signing, with the profile
provisioning_profile = "../keys/cats.mobileprovision"

[macos]
bundle_id = "com.example.cattales" # default: the iOS one
identity = "Developer ID Application: Your Name (TEAMID)"
notary_profile = "cats"            # from `xcrun notarytool store-credentials`

[steam]
app_id = 480                       # connect to Steam as this app on desktop (see Steam)
sdk = "../steamworks"              # the Steamworks SDK folder, to copy Steam's library from
```

- The icon is the window and taskbar icon on desktop, and `kulisa build` makes the Windows
  program's icon, a macOS `.icns`, an adaptive Android launcher icon, the iOS asset catalog's
  icon and the web page's icons from it. Without one, platforms show their default icon.
- `kulisa.toml` ships inside the game, so keep passwords out of it. Signing keys and profiles
  (`.jks`, `.keystore`, `.p12`, `.pfx`, `.p8`, `.pem`, `.key`, `.mobileprovision`) in the game
  folder are never packed.
- `kulisa.config` is the whole file as read-only tables (`kulisa.config.game.title`), so games
  can keep their own sections too.
- `kulisa.save.setup()` without an `id` uses `[game] id`.

## Sandbox

Scripts run in Luau's sandbox: no `io`, `os.execute` or `loadfile`; library tables and the
`kulisa` table are read-only. Game globals are fine. `print` logs through the engine.
A program that embeds the engine can add read-only tables of its own before the sandbox starts
(`kulisa_lua::HostApi`; the launcher's `launcher` table is one). Games run by the player get none.

- `require("lib/util")` loads `lib/util.luau` from the game once and returns what it
  returns. Cycles are reported.
- `kulisa.version`, `kulisa.platform` (`"windows"`, `"linux"`, `"macos"`, `"web"`,
  `"android"`, `"ios"`).
- `kulisa.log(...)`, `kulisa.now()` (seconds since start).

## Display

- `kulisa.display(width, height, mode?)`: the design resolution and scale mode: `"expand"`
  (default; like fit, but wider or taller windows see more), `"fit"` (letterboxed) or
  `"fill"` (cropped). Default 1920×1080 expand.
- `kulisa.display{ width, height, scale, aspect, orientation, phone = {...}, tablet = {...},
  desktop = {...} }`: the same with display profiles. `aspect = { "4:3", "21:9" }` limits
  the window's aspect ratio (bars beyond it; the scale mode applies inside), so 32:9 monitors
  do not show areas the art never painted. `orientation`: `"auto"` (default: follows the
  design's shape), `"landscape"`, `"portrait"` or `"any"`. Android and iOS lock to it; on the
  web it locks once the page is fullscreen (browsers allow no earlier, and Safari never), and
  until then the game should ask the player to rotate when `screen.mismatch` is set; desktop
  windows open in that shape. `phone`, `tablet` and `desktop` override any of these for that kind of
  device (a touch screen under 600 logical pixels on its short side is a phone). Call it
  before building the scene; the profile is chosen once, at startup.
- `kulisa.screen`: `width`, `height`, `mode`, `scale` (window pixels per design unit),
  `clear` (background color), `effects` (screen post-processing, see Shaders),
  `screen:visible()` → `x, y, width, height` of the design area the window shows (in `"fit"`
  mode, the design area itself), `screen:safe()` → the same minus notches and system bars (UI
  screens that measure with these need `kulisa.on("resize", function() kulisa.ui.refresh() end)`),
  `profile` (`"desktop"`, `"tablet"`, `"phone"`), `orientation` (`"landscape"` or
  `"portrait"`, the window's shape now), `mismatch` (the device should be rotated), `touch`.
  The `display` event (`{ profile, orientation, mismatch }`) fires when these change.
- `kulisa.window`: `fullscreen` (read and write; desktop and web; on the web it also follows
  the page, which phones and tablets make fullscreen at the first tap, and the player leaving
  it), `can_quit`, `window:quit()`
  (desktop only; mobile apps and pages are closed by the player), `can_resize` and
  `window:resize(width, height)` (logical pixels; desktop windows that are not fullscreen).
- `kulisa.display` may be called again while the game runs, e.g. to switch the scale mode or the
  aspect limits from a settings screen; the camera goes back to the design center and screens
  lay out again (the profile and the window shape stay as chosen at startup).
- Testing: `KULISA_PROFILE=phone` and `KULISA_SAFE_AREA=left,top,right,bottom` (pixels) force
  a profile and insets on desktop; on the web, `?profile=phone&safe=0,40,0,30`.
- `screen:capture(width, height, image?)` → an image of the screen as it is now, drawn as if
  the window were `width`×`height` (save thumbnails). Passing an earlier capture of the same
  size reuses it.

### Transitions

A transition draws a frozen frame of the screen over the live scene and animates it away
with a shader.

- `screen:freeze()` captures the screen as it is now.
- `screen:transition{ shader, time = 0.5, ease = "linear", mask, params }` → a handle with
  `done` and `skip()`. `shader` is a shader or a path. Its `tex` is the frozen frame and
  `params.p[0].x` the progress from 0 to 1; `params` (up to 15 numbers) fill the rest, from
  `params.p[0].y` on. `mask` is an image the shader reads as `mask_tex` (image wipes). A new
  transition ends the running one. Without a freeze, it starts from the current screen.

Story `with` is frozen for you, as in Ren'Py: before a statement with its own `with`
(`scene bg with fade`), so only that statement's change transitions; and at the last
interaction (or transition) before a lone `with` line, so everything since then does. The
`stage` handler starts the transition when the event has `with` (see `templates/classic-vn`).

- `kulisa.camera`: `x`, `y` (the point shown at the design center), `zoom`, `rotation`,
  `shake_x`, `shake_y`; `camera:tween(props, opts)` with `x`, `y`, `zoom`, `rotation`;
  `camera:reset()`.

## Nodes

Constructors take one options table: `parent` (a node; default the scene root),
`center = true` (origin at the middle), and any property below.

```lua
local ui = kulisa.layer({ parallax = 0, z = 10 })
local box = kulisa.sprite({ parent = ui, x = 40, y = 40, width = 200, height = 80, tint = "#111116" })
local label = kulisa.text({ parent = box, x = 16, y = 20, text = "Hello {b}world{/b}", size = 28 })
```

| Constructor | Makes |
|---|---|
| `kulisa.group(opts)` | An empty node for grouping and clipping. |
| `kulisa.sprite(opts)` | An image (`image`: an image or path). Without one, a 100×100 white rectangle to tint. Size defaults to the image size. |
| `kulisa.text(opts)` | Rich text (`text`, `font`, `size`, `line_height`, `color`, `wrap` width, `align`: `left`/`center`/`right`/`justified`, `cps` typewriter speed (0 = instant, the default), `fade`). |
| `kulisa.layer(opts)` | Content that moves with the camera by `parallax` (1 = world, 0 = fixed to the screen), with optional `effects`. |
| `kulisa.target(opts)` | Renders its children into a `width`×`height` texture (`clear`, `effects`); show it with a sprite whose `image` is `target.texture`. |

Properties (read and write unless noted):

| Property | Nodes | Meaning |
|---|---|---|
| `x`, `y`, `rotation`, `scale`, `scale_x`, `scale_y`, `origin_x`, `origin_y` | all | Transform relative to the parent; rotation in radians. |
| `z` | all | Draw order among siblings; negative children draw behind their parent. |
| `opacity`, `visible`, `tint`, `blend` | all | `blend`: `alpha`, `add`, `multiply`, `screen`. |
| `clip` | all | `{ x, y, width, height }` (a list of four numbers) in local units, or nil. |
| `shader`, `params` | all | A shader for this node and up to 16 numbers for it. |
| `mask` | all, after `shader` | A second image for the shader (`mask_tex`), e.g. a wipe mask. |
| `slice`, `slice_scale` | sprites | Nine-slice borders in image pixels: one number for all four or `{ left, top, right, bottom }`. Corners keep their size (times `slice_scale`, default 1), edges and the middle stretch. |
| `parent` | all | Reparents (nil = the root). |
| `kind` | all, read-only | `group`, `sprite`, `text`, `layer`, `target`. |
| `width`, `height` | sprites (read on all) | Size in local units. |
| `image` | sprites | An image or path. Changing it keeps the size. |
| `uv` | sprites | The part of the image to show: `{ u0, v0, u1, v1 }` from 0 to 1 (nil for all of it). |
| `parallax`, `effects` | layers (`effects` also targets) | See constructors. |
| `clear`, `texture` (read-only) | targets | See constructors. |
| `text`, `font`, `size`, `line_height`, `color`, `wrap`, `align`, `cps`, `fade` | text | Setting `text` restarts the typewriter. |
| `complete`, `duration` (read-only) | text | Whether the typewriter finished; its total time. |

Methods: `node:remove()`, `node:exists()`, `node:add(child)`, `node:children()`,
`node:contains(x, y, alpha?)` (design point inside the node, after all transforms, camera and
parallax; see Hit testing), `node:tween(props, opts)`, and for text `node:skip()`,
`node:restart()`.

### Hit testing

- `node:contains(x, y, alpha?)`: whether the design-space point is on the node's drawn area:
  a sprite's rectangle, a mesh's triangles (so deformed meshes are hit where they are drawn),
  text glyph boxes. Groups and layers have no area. With `alpha` (a number from 0 to 1, or
  `true` for 0.5) the pixel under the point must be at least that opaque: pixel-perfect clicks
  on irregular sprites. Alpha comes from the image file the sprite or mesh uses, decoded on the
  first test; images that are not files (captures, render targets, text glyphs) count as
  opaque.
- `kulisa.pick_all(x, y, { root?, alpha? })` → the nodes under the point, topmost first (the
  reverse of draw order). Hidden and fully transparent nodes (and their children), points
  outside a node's `clip`, and render-target contents are skipped. `root` limits the search to
  that node's subtree.
- `kulisa.pick(x, y, { root?, alpha?, filter? })` → the topmost node, or nil. `filter(node)`
  can reject nodes (return false) to look through them.

### Meshes

`kulisa.mesh(opts)` makes a node drawn as a triangle mesh whose vertices you edit every
frame: cloth, peeling film, bendy sprites. It batches with everything else and takes `image`,
`tint`, `shader`, `blend` and the other node properties.

```lua
-- A grid of 8x8 cells covering the image (vertices run row by row, numbered from 1).
local flag = kulisa.mesh{ image = "flag.png", cols = 8, rows = 8, x = 400, y = 200 }
kulisa.on("update", function()
    for r = 0, 8 do
        for c = 0, 8 do
            local i = flag:vertex_at(c, r)
            local x, y, u, v = flag:vertex(i)
            flag:set_vertex(i, x, y + math.sin(kulisa.now() * 4 + c) * 6 * (c / 8))
        end
    end
end)

-- Or raw geometry: `positions` (x, y pairs), optional `uvs` (u, v pairs, 0..1 over the image)
-- and `colors` (r, g, b, a groups in 0..1, sRGB), and `indices` (vertex numbers, from 1).
local tri = kulisa.mesh{ positions = { 0, 0, 100, 0, 0, 100 }, indices = { 1, 2, 3 } }
```

- Options: `image` (default a white pixel), grid: `cols`, `rows` (cells), `width`, `height`
  (default the image size, or 100); raw: `positions`, `uvs`, `colors`, `indices`; both: `data`.
- Read-only: `vertex_count`, `triangle_count`, `cols` and `rows` (grids; nil otherwise).
  `width`/`height` are the far edge of the vertices. `image` can be changed.
- Bulk setters take a flat table or a Luau `buffer` of 32-bit floats (indices: `u32`) and need
  one entry per vertex: `mesh:set_positions(data)`, `set_uvs`, `set_colors`, `set_data`,
  `set_indices`. `mesh:positions(buf?)`, `uvs(buf?)`, `colors(buf?)`, `data(buf?)` return a flat
  table, or fill `buf`. Reusing one buffer per frame avoids allocating.
- `data` is four numbers per vertex (default zeros) that shaders read as `in.data`, interpolated
  across triangles: surface normals, heights, flags, anything a custom shader wants. They are
  passed as they are (not color managed, unaffected by `tint` and `opacity`) and stored as 16-bit
  floats on the GPU, so keep values within about ±1000 and expect three decimals near 1.
- Per vertex (numbered from 1): `mesh:vertex(i)` → `x, y, u, v`; `mesh:set_vertex(i, x, y, u?,
  v?)` (UVs change only when both are given); `mesh:set_color(i, color)`;
  `mesh:vertex_at(col, row)` → the number of a grid vertex (columns `0..cols`).
- `mesh:set_geometry{ positions, uvs, colors, data, indices }` replaces everything, including the
  vertex count (the mesh stops being a grid).
- A mesh has at most 65,536 vertices. Small images share atlas pages, so without a `shader`
  UVs outside 0..1 would read a neighbour's pixels: keep plain meshes inside 0..1. (A node
  with a `shader` reads its image through a texture of its own, see Shaders.)
- `node:contains` and `kulisa.pick` test the triangles, so a deformed mesh is hit where it is drawn.

### Particles

`kulisa.particles(opts)` makes a particle system: fire, snow, sparks, fireflies, dust. Particles are
simulated on the GPU: the engine writes a small record when one is born, and the vertex shader
works out where it is, how big, which color and which sprite frame from the system's clock, so
thousands cost the CPU almost nothing. It works everywhere, WebGL2 included (no compute shaders).

```lua
local embers = kulisa.particles{
    x = 960, y = 900, capacity = 800,
    rate = 120, shape = "line", width = 300,         -- born along a 300-unit line
    direction = -90, spread = 30, speed = { 40, 120 }, -- upwards (degrees; 0 is right, 90 down)
    life = { 1.5, 3 }, size = { 18, 2 }, gravity = -20, drag = 0.6, wander = { 12, 0.7 },
    colors = { "#fff3b0", "#ff8a3a", "#ff200000" },   -- over the life: start, middle, end
    blend = "add",
}
embers:burst(50)                       -- 50 more now (optionally at x, y in the node's space)
embers.emitting = false                -- stop emitting; live particles finish their life
```

The node itself moves, rotates, scales, fades and parallaxes like any node (particles live in its
space). Options (also for `ps:set{...}`, which changes any of them later):

| Option | Meaning |
|---|---|
| `capacity` | How many can live at once (default 500; only when creating). The oldest are reused. |
| `image` | The particle's image (default a soft round dot); `frames = { cols, rows }` makes it a sprite sheet: a random frame per particle, or `animate = true` to play the frames over the life. |
| `rate`, `emitting` | Particles per second, and whether it emits (default 30, true). |
| `emitter` | `{ x, y }`: where they are born in the node's space (also `emitter_x`, `emitter_y` properties). |
| `shape` | `"point"` (default), `"rect"` (`width`, `height`), `"circle"` or `"ring"` (`radius`), `"line"` (`width` long, `shape_angle` degrees). |
| `direction`, `spread` | Degrees: the direction they fly (default -90, up) and the full angle around it (default 45). |
| `speed`, `life`, `scale`, `spin` | A number or `{ min, max }` picked per particle: units per second, seconds, a size multiplier, degrees per second. |
| `rotation` | Starting rotation in degrees, or `"random"`. |
| `size` | Size in units at birth and death: a number or `{ start, end }`. |
| `colors` | One color, or two or three over the life (with alpha; `tint` and `opacity` of the node multiply). |
| `tints` | A list of colors; each particle takes one at random. |
| `fade` | Fade in and out as fractions of the life: a number or `{ in, out }` (default `{ 0.1, 0.3 }`). |
| `gravity` | A number (down) or `{ x, y }`, units per second squared. |
| `drag` | Slows them down: velocity shrinks by `exp(-drag * age)`. |
| `wander` | Sideways drift: `{ amplitude, frequency }` or just the amplitude. |
| `stretch` | Stretches each particle along its velocity (sparks, rain): length grows by `stretch * speed`. |
| `time_scale` | The system's clock speed (0 pauses it). |
| `warm_up` | Seconds of emission to start with (only when creating), so a fire is burning from the first frame. |
| `seed` | Seeds the random numbers (repeatable effects). |

Read-only: `alive` (particles alive now), `capacity`, `clock`. Methods: `ps:burst(n, x?, y?)`,
`ps:reset()` (removes them all), `ps:set{...}`.

A `shader` gives particles a custom look: the same `fn fragment(in: VertexOut)` as for sprites, where
`in.uv` runs over the particle (its frame), `in.color` is its color, and `in.data` is
`(life fraction 0..1, random seed 0..1, age in seconds, speed)`. Particle shaders cannot define
`vertex`.

Text markup: `{b}`, `{i}`, `{color=#hex}`, `{size=N}`, `{font=Name}`, `{wave}`, `{shake}`,
`{ruby=reading}`, `{speed=factor}` (typewriter speed), `{w=secs}` (typewriter pause); `{{` is a literal brace.

## Tweens and tasks

`node:tween(props, opts)` animates `x`, `y`, `rotation`, `scale`, `scale_x`, `scale_y`,
`opacity` and `tint` to the given values. `opts` is a duration in seconds or
`{ time, ease, delay, repeat, yoyo }`; `repeat = -1` repeats forever (`repeat` is a Luau keyword, so write `["repeat"] = -1`). Eases: `linear`,
`in_quad`, `out_quad`, `in_out_quad`, `in_cubic`, `out_cubic`, `in_out_cubic`, `in_sine`,
`out_sine`, `in_out_sine`, `in_back`, `out_back`, `in_out_back`, `out_elastic`,
`out_bounce`. A new tween takes over the properties it animates from older ones. The
returned handle has `done` and `cancel()`.

`kulisa.animate(node, transform, opts?)` plays a sequence: a story `transform` by name, or
`{ steps = { { props = { y = -20 }, time = 0.5, ease = "out_quad" }, ... }, times = 1 }` (`times = 0`
loops forever). `x`, `y` and `rotation` are offsets from where the node is, `scale`, `scale_x` and
`scale_y` multiply, and `opacity` is absolute. `{ instant = true }` jumps to the end, and a loop
stays put. The handle has `done` and `cancel(reset?)`, where `reset` puts the node back.
`kulisa.story.transform(name)` gives the table.

`kulisa.frames(sprite, { cols, rows, fps?, from?, to?, loop? })` shows the sprite's image as a sprite
sheet, numbered from 1 across then down, and resizes the sprite to one frame. With `fps` it plays;
`loop = false` stops at the end. The handle has `frame`, `done`, `show(n)` and `stop()`.

Tasks are coroutines the engine resumes every frame:

```lua
kulisa.spawn(function()
    kulisa.await(logo:tween({ opacity = 1 }, { time = 0.5, ease = "out_cubic" }))
    kulisa.wait(2)
    logo:tween({ opacity = 0 }, 0.5)
end)
```

- `kulisa.spawn(fn, ...)` → `ok, err`. `main.luau` itself runs as a task.
- `kulisa.wait(secs)`; `kulisa.await(tween_or_fn)` waits for `handle.done` or until
  `fn()` returns true. Only inside tasks.

## Events and input

`kulisa.on(event, fn)` → id; `kulisa.off(id)`.

| Event | Arguments |
|---|---|
| `update` | `dt` |
| `press`, `release` | `x, y, button, id` (`left`, `right`, `middle`, `touch`), design units; `id` is the pointer (0 is the mouse, each finger has its own from 1) |
| `move` | `x, y, id` |
| `key`, `key_up` | name: `space`, `enter`, `escape`, `left`, `right`, `up`, `down`, `pageup`, `pagedown`, `f1`…`f12`, `back`, or the character (`a`, `1`) |
| `tap`, `long_press` | `x, y`: a short press without moving (also a mouse click), or a press held for half a second |
| `swipe` | `direction` (`left`, `right`, `up`, `down`), `x, y` where it started |
| `pinch` | `factor, x, y, total`: two fingers moved; `factor` is the distance now over the distance at the last event, `total` over the distance when the second finger landed, `x, y` the midpoint |
| `rotate` | `delta, x, y, total`: radians the line between two fingers turned (positive is clockwise on screen) since the last event, and since the second finger landed |
| `pad_press`, `pad_release` | `button, pad`: a gamepad button, see Gamepads |
| `pad_axis` | `axis, value, pad` |
| `text` | `string`: text typed or committed by an IME, while a text field is active (see Text input) |
| `preedit` | `string, from, to`: IME composition in progress (byte range of the selection) |
| `pad_connect`, `pad_disconnect` | `pad, name` / `pad` |
| `wheel` | lines; positive is up |
| `resize` | window `width, height` in pixels |
| `error` | message |
| `display` | `{ profile, orientation, mismatch }`, see Display |
| `quality` | the tier, when it changed (see Quality) |
| `reload` | a save slot, or nil: the game restarted for live reload (see Development runs) |
| `say`, `menu`, `input`, `pause`, `end`, `stage`, `restore` | see Story |

`kulisa.input.cursor(name?)` sets the mouse cursor (desktop and browsers): `default`, `pointer`,
`text`, `move`, `grab`, `grabbing`, `crosshair`, `wait`, `progress`, `help`, `not_allowed`,
`ew_resize`, `ns_resize`, `nwse_resize`, `nesw_resize`, `zoom_in`, `zoom_out` or `hidden`; nil gives
the choice back to UI widgets and hotspots with a `cursor`.

`kulisa.input.pointer()` → `x, y` or nil (the primary pointer); `kulisa.input.pointers()` →
`{ { id, x, y, touch, down }, ... }`, the mouse and every finger; `kulisa.input.down(key)` →
whether a key is held. See Gamepads for the pads.

The primary pointer is the first finger down, or the mouse when none is. It drives hover, the
UI and the `tap`/`long_press`/`swipe` gestures; other fingers only produce `press`, `move`,
`release` (with their `id`) and join `pinch`/`rotate`. Two fingers that landed on the game
(not on a button, draggable or hotspot) make a pinch; a second finger cancels a tap in progress.

Shown screens see the left button and touches first (topmost first), then draggables and
hotspots (see Interaction). What a button, slider or scroll takes, what a draggable or a
blocking hotspot takes, and anything over a modal screen, does not reach `press`, `release`,
gestures or `wheel`. Other buttons and keys always reach the handlers.

## Gamepads

Gamepads work on Windows, Linux, macOS and in browsers (the Gamepad API; a page sees a pad
after the player presses a button on it). Android and iOS gamepads are not wired up yet.

- Buttons: `a b x y` (by position: `a` is the bottom one), `lb rb`, `lt rt` (triggers as
  buttons), `back start guide`, `ls rs` (stick clicks) and the d-pad `up down left right`.
  Events `pad_press` and `pad_release` carry the button and the pad's number.
- Axes: `lx ly rx ry` run from -1 (left, up) to 1 (right, down) with a dead zone already
  applied; `lt rt` from 0 to 1. `pad_axis` fires when a value changes.
- `kulisa.input.pad_down(button, pad?)` → whether a button is held, on that pad or any;
  `kulisa.input.pad_axis(axis, pad?)` → the value (the strongest across pads without `pad`);
  `kulisa.input.pads()` → `{ { id, name }, ... }`.
- While a UI screen takes navigation (see UI), the d-pad, left stick and A do not reach
  `pad_press`; everything else does. The right stick scrolls lists on such screens.

## Text input

Text fields are made in Luau on top of a few engine pieces, so games can build their own.

- `kulisa.input.start_text{ id = "widget id" }` (or `{ rect = { x, y, width, height } }`
  in design units; both optional) tells the platform a field has the focus: the soft keyboard
  appears on phones, input methods (Japanese, Chinese) turn on with their window by the field,
  the `text` event delivers what the player types or, in browsers, pastes, and `preedit` what an
  input method has not finished yet. `kulisa.input.stop_text()` ends it;
  `kulisa.input.text_active()` asks.
  While an on-screen keyboard covers the named field, the whole view lifts (and settles back when
  the keyboard goes) so the field stays above it, input still hitting what is drawn;
  `kulisa.input.keyboard_height()` gives the keyboard's height in design units. The keyboard's
  height comes from the window insets on Android, the visual viewport in browsers and keyboard
  notifications on iOS (`ui.input` names itself, so its fields need nothing extra).
- While text is active, characters arrive as `text` and not as `key` (so a game's `a` or `h`
  shortcuts stay quiet); named keys (`backspace`, `delete`, `left`, `right`, `home`, `end`,
  `enter`, `escape`, ...) still arrive as `key`, and repeat while held. Keyboard navigation of
  UI screens gives its keys back to the field.
- `ui.input{ id, value = signal, placeholder, max_length, password, on_change, on_submit,
  edit, size, font, color, placeholder_color, ... }` is a text field widget: a button (it takes any
  button property, `hover_*` included) showing the text with a blinking caret. Clicking it, or
  Enter / A on it, starts editing: typing inserts at the caret, Backspace, Delete, arrows,
  Home and End edit, Enter calls `on_submit(text)` and stops, Escape stops; an input method's
  unfinished text shows dimmed at the caret. `value` is a
  signal that always holds the text; `id` is required. The field stops editing after the
  frame's handlers have run, so a game's own `enter` handler can still check
  `kulisa.input.text_active()` to tell Enter was meant for the field.
  `edit = true` starts editing as soon as the field shows (once for each `value` signal), as for
  a question that waits for the answer.
  Editing also stops when the field's screen is hidden.
## Sensors and haptics

- `kulisa.sensors.available()` → whether the device has motion sensors (phones and tablets;
  browsers on touch devices; desktops have none). `kulisa.sensors.enable(on?)` starts (default)
  or stops reading. Browsers on iOS ask the player for permission, which only works when
  `enable` is called while handling a tap, press or click.
- Readings are in the screen's frame, whichever way the device is turned (x to the right of the
  screen, y up it, z out of it), and nil until the first one arrives: `kulisa.sensors.gyro()` →
  `x, y, z` rotation speed in rad/s;
  `kulisa.sensors.gravity()` → `x, y, z` m/s², the direction gravity pulls (a device lying face
  up reads `0, 0, -9.8`, one held upright `0, -9.8, 0`); `kulisa.sensors.tilt()` → `x, y` from
  -1 to 1 (1 is 45 degrees): x is positive with the right edge down, y with the top edge
  leaning away from you, 0, 0 when held upright.
- `kulisa.haptics.available()` and `kulisa.haptics.pulse(strength?, seconds?)`: a vibration on
  phones (Android: amplitude and duration; browsers: duration, where supported; iOS: an impact
  of that strength) or a rumble on gamepads that have one. `strength` is 0 to 1 (default 0.5),
  `seconds` up to 2 (default 0.05). Calls on platforms without haptics do nothing; a script
  cannot queue more than a few pulses per frame.

## Translations

Each `lang/<code>.txt` in the game is a language (`ja`, `pt-BR`). `kulisa translate <code>` writes
it from the game's text, and the story's lines, menus and character names need nothing else.

- `kulisa.t(text, vars?)` → `text` in the current language, or as it is. `{name}` takes
  `vars.name`, in the original and the translation: `t("Page {n}", { n = 2 })`. `kulisa translate`
  finds literal strings passed to `t(...)` or `kulisa.t(...)`.
- `kulisa.lang.mark(text)` → `text`. Marks a string for `kulisa translate` where `t` would come too
  early, like an item's name in a table built at startup. Pass it through `kulisa.t` when drawing.
- `kulisa.lang.list()` → `{ { code, name }, ... }`, the game's own language first (`[game] language`
  and `language_name`, default `en`, `English`).
- `kulisa.lang.current()` → the code. `kulisa.lang.set(code)` switches now, including the line on
  screen and every shown screen, remembers the choice and fires the `language` event. The story
  sends its current line again, with `replay = true`: games that keep a log replace the last entry.
- The first start follows Steam's language, then the system's. `KULISA_LANG` (web: `?lang=`)
  forces one for testing.

## Speech

Reads text aloud with the voice the system already has, for self-voicing and the like.

- `kulisa.speech.available()` → whether this system can. Linux needs speech-dispatcher (`spd-say`).
- `kulisa.speech.say(text, { interrupt = true, volume = 1, language = current })`. Markup is left
  out. With `interrupt = false` it waits for what is being said. `language` picks the voice where
  the platform can (not on Windows, which uses the system's default voice).
- `kulisa.speech.stop()`.
- `kulisa.ui.focused_text()` → what the focused widget says, without markup, so menus can be read
  out as the keyboard or gamepad moves through them.

## Steam

With `[steam] app_id` in `kulisa.toml` and Steam's library next to the program (`kulisa build`
copies it from `[steam] sdk`), desktop games connect to Steam when they start. Every call is
safe without it, returning `false` or `nil`, so one script serves every platform and store.

- `kulisa.steam.available()` → whether the game is connected to Steam.
- `kulisa.steam.unlock(id)` → whether Steam took it. Sends it to Steam at once, which shows the
  toast. `id` is the achievement's API name from Steamworks. `kulisa.steam.clear(id)` locks it
  again (for testing). `kulisa.steam.unlocked(id)` → `true`, `false`, or `nil` without Steam or
  for an unknown achievement. `kulisa.steam.progress(id, current, max)` shows a progress toast.
- `kulisa.steam.stat(name)` → number, or `nil`. `kulisa.steam.set_stat(name, value)` → whether
  Steam took it. `kulisa.steam.store()` sends changed stats: call it at meaningful moments, like
  the end of a chapter, not every frame.
- `kulisa.steam.language()` → the language Steam runs the game in (`english`, `japanese`), or
  `nil`.

## Timers

- `kulisa.after(secs, fn)` runs `fn` once after `secs` seconds of game time; `kulisa.every(secs,
  fn)` runs it every `secs` (at most once per frame). Both return a handle with `cancel()` and
  `done` (true once cancelled, or after an `after` fired), so tasks can `kulisa.await(handle)`.
  Errors in callbacks are reported like handler errors.

## Interaction

Dragging, dropping and clickable areas in the scene (the UI has its own buttons). Each takes the
node it is about, and options. Areas are the node's drawn area (a sprite, mesh or text, or any
descendant's, so a group of parts works); `rect = { x, y, width, height }` or `polygon = { x1,
y1, x2, y2, ... }` give a shape in the node's own space instead (an empty group can be a hit
area); `alpha` (a number 0 to 1 or `true`) makes see-through pixels not count, as in `contains`.
Overlapping things are resolved by what is drawn on top. All of them have `enabled` (read and
write) and `remove()`; they go away on their own when their node is removed.

```lua
local coin = kulisa.sprite{ image = "coin.png", x = 100, y = 100 }
local slot = kulisa.sprite{ image = "slot.png", x = 600, y = 300 }

kulisa.drag(coin, { tag = "coin", alpha = 0.1, on_drop = function(i) print("landed in", i.zone) end })
kulisa.drop_zone(slot, { accept = "coin", capacity = 1, on_reject = function() shake(slot) end })
```

Callbacks get one table: `node` (the dragged node, or the hotspot's), `zone` (the zone's node,
when there is one), `x`, `y` (design units), `pointer` (id), `from_x`, `from_y` (where the node
started), `moved` (it traveled beyond a few units) and `accepted`.

- `kulisa.drag(node, opts)` → handle (`dragging`, `cancel()`). The node follows the pointer.
  Options: `tag` (a string zones can ask for), `bounds = { x, y, width, height }` (limits the
  node's position in its parent), `axis = "x" | "y" | "both"`, `lift` (default true: draw on top
  while dragged), `home = "rejected"` (default: return after a zone refused it) `| "always"
  | "never"`, `snap_time` (seconds, default 0.15), and callbacks `on_start`, `on_move`,
  `on_drop` (released and staying: accepted by a zone, or let go in the open), `on_reject`
  (refused by a zone, or returned because `home = "always"`), `on_click` (released without
  moving; no `on_drop`) and `on_end` (always last; `accepted`, `zone`). A press on a draggable
  does not reach `press`. Several fingers can drag different nodes at once.
- `kulisa.drop_zone(node, opts)` → handle (`occupants`, `clear()`). Options: `accept` (a tag,
  a list of tags, or `function(info) -> boolean` called with `info.node` and `info.zone`; default
  anything), `capacity` (how many it holds at once), `snap = "center"` (default) `| "none" |
  { x, y }` (an offset from the center): an accepted node slides so its center is on the zone's
  center, `by = "pointer"` (default) or `"center"`: whether the pointer or the node's center
  must be over the zone, and callbacks `on_enter`/`on_leave` (while a dragged node is over it,
  accepted or not), `on_drop` (accepted), `on_reject`.
- `kulisa.hotspot(node, opts)` → handle (`hovered`): a clickable area. Callbacks `on_click`
  (pressed and released on it), `on_press`, `on_release`, `on_enter`, `on_leave` (the mouse; the
  UI and drags hide it). Options: `priority` (higher wins over what is drawn on top; default 0)
  and `block` (default true: its presses do not reach `press`), `cursor` (a cursor name shown
  while the mouse is over it, see Events and input).

## UI

Screens are functions that return a tree of widgets. They rebuild when a signal they read
changes, when `show` passes new props, after each story step (so they can show story state),
and on `kulisa.ui.refresh`. Widgets are matched to the previous build by `key` (or position),
so their nodes, hover state, scroll position and running typewriter survive rebuilds.

```lua
local ui = kulisa.ui
local who = ui.signal("Mila")

ui.screen("say", function(props)
    return ui.box{ anchor = "bottom", width = "80%", height = 240, margin = 24,
        background = "gui/frame.png", slice = 24, padding = { 24, 32 },
        ui.text{ text = who, size = 30, color = "#e8a0bf" },
        ui.text{ id = "line", text = props.text, size = 34, cps = 40, y = 48 },
    }
end, { z = 100, area = "design" })

ui.show("say", { text = "Hello." })
who:set("Ren") -- the screen rebuilds next frame
```

- `ui.signal(value)` → a signal: `s()` or `s:get()` reads it (and subscribes the screen being
  built), `s:peek()` reads without subscribing, `s:set(v)` changes it. A signal can also be
  given directly as a widget property (`text = who`). Create signals once, not in screens.
- `ui.screen(name, fn, { z = 100, modal = false, nav = modal, area = "safe" })` defines a screen.
  `fn(props)` returns one widget. `z` orders screens (higher on top). `modal` screens block
  pointer input to everything below. `area` is what the screen's root is laid out in:
  `"safe"` (the visible screen minus notches and system bars), `"screen"` (the whole visible
  screen), `"design"` (the design resolution's rectangle, for text boxes that should stay
  readable on ultrawide screens) or `{ x, y, width, height }` in design units (windows, panels,
  popups).
- `ui.place(name, { x, y, width, height })` lays a screen out in that rectangle from now on: moving
  a window. A move that keeps the size only shifts the laid out widgets (no layout, no text
  measuring), so dragging windows every frame is cheap. `ui.set_z(name, z)` changes a screen's
  order (raising a window).
- `ui.show(name, props?)` shows a screen (or rebuilds it with new props) right away;
  `ui.hide(name)`, `ui.shown(name)`, `ui.refresh(name?)` (all shown screens without a name),
  `ui.flush()` (rebuild what is due now instead of next frame).
- `ui.find(screen, id)` → the node of a widget with that `id`: the text node of a text (with
  `complete`, `skip()`, ...), the sprite of an image, the group of a box. `ui.bounds(screen,
  id)` → `x, y, width, height`. `ui.layer(screen)` → the screen's layer (tween its
  `opacity` to fade a screen).

### Keyboard and gamepad navigation

Screens with `nav = true` (modal screens by default) can be used without a pointer. The
topmost such screen takes the arrow keys, the d-pad and the left stick (they move focus to the
nearest button or slider in that direction, and repeat while held), Enter, Space and the A
button (click the focused button), and Page Up/Down (scroll a list on it). While a screen
takes them, those inputs do not reach `key` or `pad_press`, and the keys' releases do not
either. On a focused slider, left/right (or up/down for a vertical one) change the value by
`step`, or by a twentieth of its range. If nothing is focusable, the arrows scroll the screen's
scroll widget.

Focus starts after the first arrow, d-pad or stick press (Enter, Space and A do nothing to a
screen with nothing focused: they also advance stories), on the widget with `autofocus = true`
or else the first one; screens that open afterwards get a focus right away, until the mouse
or a touch is used again, which drops it. A focused widget looks hovered (`hover_*` properties
and the button's children follow), and a scroll moves to keep it on show.

- `ui.screen(name, fn, { nav = true })`: whether a screen takes navigation.
- Widget property `autofocus = true`: where focus starts.
- `ui.focus(screen, id)` → whether the widget with that `id` took focus; `ui.focused()` →
  `screen, id` of the focused widget (or nil); `ui.unfocus()`.

### Widgets

Each constructor takes one table: properties by name, children in the list part (nested
lists are flattened; `false`/`nil` entries are skipped, so `cond and ui.text(...)` works).

| Widget | Is |
|---|---|
| `ui.box{}` | A container; children are placed by their `anchor` (an overlay). `layout = "row"` or `"column"` makes it a stack. |
| `ui.row{}`, `ui.column{}` | Stacks: children side by side or top to bottom, with `gap`, `align` (cross axis: `start`, `center`, `end`, `stretch`) and `justify` (`start`, `center`, `end`, `between`). |
| `ui.grid{ columns = n }` | Rows of `n` equal cells with `gap`; `align` places children in their cells. |
| `ui.text{ text, size, font, color, align, line_height, cps, fade }` or `ui.text("Hi", { ... })` | Rich text (markup as in `kulisa.text`). Wraps at the width it gets; `align`: `left`, `center`, `right`, `justified`. |
| `ui.image{ image, tint, slice }` | An image (path or image); sized to the image unless given a size. |
| `ui.button{ on_click, selected, disabled, ... }` | A box that takes clicks (press and release on it). Any box with `on_click` is a button. |
| `ui.slider{ value, min = 0, max = 1, step, on_change, vertical, thumb_size = 32, bar, thumb }` | Drag to set a value; `on_change(v)` runs while dragging. `background` is the track, `bar` the filled part, `thumb` the handle (colors or images). |
| `ui.scroll{ direction = "vertical", start = "end" }` | A clipped viewport; its children stack and scroll with the wheel or by dragging. `start = "end"` keeps it scrolled to the end as content grows (backlogs). |
| `ui.input{ id, value = signal, ... }` | A text field, see Text input. |
| `ui.node{ node = n }` | A node the game made, placed by the layout (custom displayables). It is hidden, not removed, when the widget goes away. |
| `ui.spacer{}` | Empty space that takes what is left in a row or column. |

Properties every widget takes:

| Property | Meaning |
|---|---|
| `key`, `id` | `key` matches the widget across rebuilds (lists that change order); `id` is for `ui.find`. |
| `width`, `height` | A number, `"50%"` of the parent's content box, `"fill"` (the rest of a row or column, shared by `grow`, default 1; elsewhere the whole parent) or `"auto"` (fit the content, the default). |
| `min_width`, `min_height`, `max_width`, `max_height` | Limits. |
| `padding`, `margin` | A number, `{ vertical, horizontal }` or `{ top, right, bottom, left }`. |
| `anchor` | Where the widget sits in an overlay box: `top_left` (default), `top`, `top_right`, `left`, `center`, `right`, `bottom_left`, `bottom`, `bottom_right`, or `{ x, y }` in 0..1. |
| `x`, `y` | Moves the widget after layout. |
| `background`, `tint`, `opacity`, `slice`, `slice_scale` | A color (`"#rrggbb"`, `{ r, g, b, a }`), an image (path or image) or a tinted image (`{ image = ..., tint = ... }`) behind the widget; `tint` multiplies the background; opacity of the widget and its children; nine-slice borders for an image background (sliders' bars use them too). |
| `color` | Text color. |
| `block = true` | Takes presses inside it, so they reach neither the screens below nor the game (a window's body). |
| `clip = true` | Clips the children to the widget's box (a window's content). |
| `on_press(x, y)` | Runs when a press lands inside the widget, before a child button reacts (focusing a window). The widget takes presses like `block`. |
| `on_drag(e)` | Makes the widget draggable. Runs with `e.phase` `"start"` (the pointer moved a few units while pressed), `"move"` and `"end"` (released), and `e.x`, `e.y`, `e.start_x`, `e.start_y`, `e.dx`, `e.dy` (from the press). A drag is not a click: `on_click` runs only when the pointer did not move. Title bars, resize grips, icons. |
| `cursor` | The mouse cursor while over the widget (or dragging it), see Events and input. |
| `visible = false` | Leaves the widget out. |
| `hover_*`, `pressed_*`, `selected_*`, `disabled_*` | Any of `background`, `tint`, `opacity`, `color`, `image`, `bar`, `thumb`, `slice`, `slice_scale` for that state, e.g. `hover_background`, `selected_color`. Widgets inside a button follow the button's state. |

## Assets

- `kulisa.load_image(path)` → image (`width`, `height`). PNG, JPEG, WebP. Cached.
- `kulisa.preload(path)` or `kulisa.preload({ paths })`: decodes images on worker threads, so
  showing them later does not hold up a frame (a large background takes 10 to 60 ms to decode).
  Loading one that is still decoding waits for it. Pair it with `kulisa.story.upcoming()`. In
  browsers it does nothing; images decode when they are used.
- `kulisa.load_shader(path)` → shader. Cached.
- `kulisa.load_font(path)` → the family names it added (use them as `font`). The engine
  bundles no fonts, so load one before showing text.
- `kulisa.read_text(path)`, `kulisa.exists(path)`, `kulisa.list(dir)`. The answers of `exists`
  and `list` are kept (games ask on every line); live reload forgets them when files change.

### Shaders

WGSL defining `fn fragment(in: VertexOut) -> vec4<f32>` (premultiplied linear color),
optionally `fn vertex(in: VertexIn) -> VertexOut`. The engine provides `tex`, `samp`,
`mask_tex`, `mask_samp` (the node's `mask`, white without one), `globals.time`,
`globals.resolution`, `params.p[0..4]` (the 16 numbers as four `vec4`s) and, in `fragment`, the
interpolated `in.uv`, `in.color`, `in.pixel` (target pixels) and `in.data` (a mesh's `data`,
zero for other nodes). On a sprite or mesh with a `shader`, `in.uv` runs 0..1 over its image
(or the `uv` you gave a mesh) whatever the image's size, so procedural shaders can use it as
coordinates, and UVs may leave 0..1 (the image is clamped, not read from a neighbour). See
`demos/smoke/shaders`. `effects` lists are `{ shader, ... }` or
`{ { shader = s, params = { ... }, mask = image }, ... }` and run in order.

Effect entries can also take:

- `scale` (above 0, at most 1): the effect renders at that fraction of the pass's size, so
  blur and bloom can work on small images (`globals.resolution` is the effect's own output size).
  The last effect always writes the full-size result.
- `input`: what `tex` is. By default the previous effect's output (what was drawn, for the first);
  `"source"` is what was drawn before any effect, and a number is the output of that earlier
  effect in the list (counting from 1).
- `mask` as `"source"` or a number: `mask_tex` reads that image of the chain instead of an image
  file, so an effect can combine two stages (bloom adds a blurred bright pass to the source).

```lua
kulisa.screen.effects = {
    { shader = bright, scale = 0.5 },                -- 1: bright parts, half size
    { shader = blur, scale = 0.25 },                 -- 2: blurred down
    { shader = blur, scale = 0.125 },                -- 3
    { shader = blur, scale = 0.25 },                 -- 4: and back up
    { shader = combine, mask = "source", params = { 0.8 } },  -- the drawn scene + the glow
}
```

Everything is plain render passes, so chains work under WebGL2. Images no later effect reads are
reused, so a chain of full-size effects ping-pongs between two textures.

## Audio

Channels: `music` and `voice` (one sound at a time, crossfading) and `sound` (overlapping).

- `kulisa.audio.play(channel, path, { loop, volume, fade, crossfade, rate, pan })`. WAV, Ogg (Vorbis or Opus), MP3,
  FLAC. `rate` is the playback speed, which also shifts the pitch (1 normal, 2 an octave up,
  clamped to 0.25 to 4); `pan` runs from -1 (left) to 1 (right).
- `kulisa.audio.stop(channel, fade?)`, `kulisa.audio.playing(channel)`.
- `kulisa.audio.volume(channel, v?, fade?)` reads or sets a channel's volume; channel
  `"master"` is the whole mix.

On the web, audio starts with the player's first click, tap or key; earlier requests for
looping music start then.

## Video

Use MP4 with H.264 video and AAC sound, the one format every system plays. Videos stay out of the
`.kpak`; builds put them beside it.

- `kulisa.video.play(path, { loop, paused, volume, channel })` starts a video and returns a handle.
  Its sound plays on `channel` (default `"music"`, which it takes over like any new sound there);
  `channel = false` leaves the sound out. The clock follows the sound, so a slow machine drops frames
  and the picture stays in time.
- The handle has `image`, for any sprite (black until the first frame, then the video's size, so give
  the sprite its own `width` and `height`), `ready` (the file has opened), `width`, `height`, `duration`,
  `time`, `paused`, `done` and `error`.
- `v:pause()`, `v:resume()`, `v:seek(seconds)`, `v:set_volume(v)`. `v:stop()` ends it for good and frees
  its image: remove sprites showing it first. Finished videos keep showing their last frame until then.
  Videos pause by themselves while a phone app is in the background.
- `kulisa.video.cutscene(path, opts)` plays one over everything, fitted to the window with black around
  it, and the game gets no input meanwhile. A click, tap, key or gamepad button skips it unless
  `skippable = false`. Takes the same options, plus `on_done`, which runs once it is over. The handle has
  `done`, `video` and `skip()`. `kulisa.video.in_cutscene()` says whether one is playing.

```luau
local v = kulisa.video.play("movies/rain.mp4", { loop = true, channel = false })
kulisa.sprite({ image = v.image, width = 1280, height = 720 })

kulisa.on("movie", function(file)
    kulisa.video.cutscene(file, { on_done = kulisa.story.next })
end)
```

On the web a video starts muted, as browsers require, and gets its sound with the player's first click,
tap or key. Its volume is the channel's at that moment times `volume`.

## Story

- `kulisa.story.load(files?)` compiles the given `.kulisa` files (default: every `.kulisa`
  file in the game). Errors name the file, line and column.
- `kulisa.story.start(label?)` runs from `label` (default `start`).
- `kulisa.story.next()` continues past the current line or pause; false while a menu or an
  `input` prompt waits.
- `kulisa.story.choose(index)` picks a menu item by its `index`.
- `kulisa.story.answer(text)` answers an `input` prompt: `text` goes into the story variable as
  a string (never run as code).
- `kulisa.story.rollback()`, `kulisa.story.roll_forward()` → whether it moved;
  `kulisa.story.can_rollback()`, `kulisa.story.can_roll_forward()`, `kulisa.story.ended()`.
- `kulisa.story.block_rollback()`: the player cannot roll back past the current line.
- `kulisa.story.seen()`: whether the current line had been seen before, in any session (for
  "skip seen text"). Seen lines are kept with the persistent data (needs `kulisa.save.setup`).
- `kulisa.story.persistent()`: the story's `persistent` table, which stories read and write as
  `persistent.seen_ending`. It outlives playthroughs and saves and does not roll back; the
  engine stores it with the persistent data (needs `kulisa.save.setup`; until then it lasts
  the session) as soon as a story line changes it, and changes made from Luau within a few
  seconds and when the game closes or suspends. Plain data only.
- `kulisa.story.vars()` (the story variables table; it also works inside Luau helpers that story
  `$` lines and conditions call, so a game's `give("key")` can change the inventory), `kulisa.story.define(name, value)`
  (a constant stories can use), `kulisa.story.stage()`.
- `kulisa.story.upcoming{ label = nil, ops = 64 }` → the images (`scene` and `show`, each as a
  list of words like `{ "bg", "park" }`) the story may reach within `ops` steps of where it is,
  or of the start of `label`: what to `kulisa.preload`. It follows jumps, calls and every side of
  conditions and menus, nearest first. Not from inside a story event (the story is busy then;
  call it from `kulisa.after(0, ...)`).

The engine never draws the story. It calls handlers, and the game decides what they look
like:

| Event | Arguments |
|---|---|
| `say` | `{ text, who, seen }`; `who` is a copy of the `Character` table (`name`, `color`, ...) plus `id`, with `[expressions]` in `name` filled in; `seen` whether the player saw this line before |
| `menu` | `items` (`{ index, text, chosen }`, hidden choices left out; `chosen` if the player picked it before), `caption` (a line or nil) |
| `input` | `prompt` (a line, like `say`'s, plus `var`: the variable it fills, or nil), `value` (what the variable holds now as text, `""` when nothing): the game shows a field and calls `answer(text)` |
| `pause` | seconds, or nil to wait for `next()` |
| `movie` | the file of a `movie` line; the game plays it and calls `next()` (see [Video](#video)). A load or rollback onto it fires this again. |
| `stage` | `{ kind = "scene" \| "show" \| "hide" \| "with", image, earlier, at, tag, with }`; `image` is the words it shows, tag first (the line's, or after `show mila -hat` what is left). `earlier` (on `show`) is the words after the tag from earlier `show`s since the tag came on stage, oldest first, each once and none that `image` has: for pictures built from parts, apply them before `image`'s. A say line with looks (`mila happy "..."`) sends a `show` (without `at` or `with`) when its speaker is on stage, before the `say`. |
| `end` | |
| `restore` | the stage `{ scene, shown = { { image, earlier, at, anim } }, tracks, looks, kept }` after rollback or load; rebuild visuals from it. `looks[tag]` holds the looks say lines gave a tag that was not on stage (for side images); `kept` is what one-line (`@`) looks put back after their line. The current line follows as a `say`, `menu` or `input`. |

`play` and `stop` lines are handled by the engine (asset paths, `fadein`/`fadeout`).

## State and saves

- `kulisa.state.register(name, { save = fn, load = fn })`: script state that rolls back
  and saves with the story. `save()` returns plain data (nil, booleans, numbers, strings,
  tables); `load(data)` restores it (`data` is nil for state a save does not have).
- `kulisa.save.setup({ id?, version? })`: the game's storage id (letters, digits, `_`, `-`;
  default `[game] id` from `kulisa.toml`) and save data version (default 1).
- `kulisa.save.write(slot, { title?, data?, thumbnail? })`: saves the story, registered state
  and optional extra `data`. The title defaults to the current line. `thumbnail` is an image
  from `screen:capture`; the save is written once its pixels come back from the GPU, a frame
  or two later, so saving never waits for the GPU. Reading saves (`load`, `list`, `exists`)
  and closing the game see it at once.
- `kulisa.save.load(slot)` → the save's `data`; restores the story (`restore` follows).
- `kulisa.save.list()` → `{ slot, title, timestamp, playtime, version, thumbnail }` per save
  (`thumbnail` is an image, or nil);
  `kulisa.save.exists(slot)`, `kulisa.save.delete(slot)`.
- `kulisa.save.migrate(from, fn)`: upgrades saves from version `from` to `from + 1`. `fn`
  gets the save body (`{ story, data }`) and changes it in place or returns a new one.
  Saves from a newer version are refused.

- `kulisa.persist.read(name)`, `kulisa.persist.write(name, data)`: plain data that is not
  part of any save and does not roll back (settings, unlocks, endings seen). Needs
  `kulisa.save.setup`. The names `seen` and `story` are the engine's (seen lines, and the
  story's `persistent` table: read it with `kulisa.story.persistent()`).

Saves live in the platform's app data folder (`%APPDATA%\<id>\saves` on Windows,
`localStorage` on the web, internal storage on Android). On desktop, `KULISA_DATA_DIR` moves
it (portable installs, tests).

## Quality

The engine picks a tier from the GPU and the device: `low` (software renderers, WebGL2 and GLES),
`medium` (phones, tablets, browsers with WebGPU, integrated GPUs) or `high` (discrete GPUs, Apple
silicon). `[quality] tier` in `kulisa.toml`, `KULISA_QUALITY=low` (desktop) or `?quality=low` (web)
choose one instead. Each tier caps the pixels drawn per frame (about 1600×900 for low, 2560×1440
for medium, 3840×2160 for high): larger windows are drawn at a lower resolution and stretched,
with layout and input unchanged. With the tier left on `auto`, three seconds under 40 fps step it
down once in a while, and `quality` fires.

- `kulisa.quality.tier` (read and write; `"auto"` returns to detection), `detected`, `auto`.
- `kulisa.quality.render_scale`: the fraction of the window's pixels drawn on each side (0.25
  to 1); set a number to fix it, `nil` to follow the tier.
- `kulisa.quality.gpu`, `kulisa.quality.backend` (`"vulkan"`, `"metal"`, `"dx12"`, `"gl"`,
  `"browserwebgpu"`).

The engine changes nothing else: games choose their own costs from the tier (particle counts,
effect chains), as `demos/parallax` does with bloom.

## Development runs

`kulisa run` (or `kulisa-player --dev GAME`, `KULISA_DEV=1`; `?dev=1` on a page served by
`kulisa run --web`) watches the game's files:

- Shaders, images and sounds reload in place (nodes keep their handles; a looping track
  restarts with the new sound). An image that changed size keeps its nodes' sizes.
- Stories recompile and continue at the same line, as with saves from an older version; an
  edited current line shows its new text.
- Anything else (Luau, `kulisa.toml`, fonts, data files) restarts the game. Before that, the
  story is saved to the hidden slot `"_reload"` (when saves are set up and a line is showing);
  after `main.luau` runs again, `reload` fires with that slot (or nil), and the game loads it the
  way its load menu does: `kulisa.on("reload", function(slot) if slot then load(slot) end end)`.
- Shift+R restarts now. Errors from a reload show in the error view; the old version keeps
  running until the file is fixed.

Slots starting with `_` are the engine's: `kulisa.save.list()` leaves them out.
