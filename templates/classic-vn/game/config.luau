-- The settings a game usually changes first. Everything here is plain data; the screens in
-- ui/ and the logic in game/ read it.

local config = {}

-- Title, version, save id and display shape live in kulisa.toml.
config.title = kulisa.config.game.title
config.version = kulisa.config.game.version
config.display = kulisa.config.display
-- Bump when story variables change shape, and add a kulisa.save.migrate step (main.luau).
config.save_version = 1

config.fonts = { "fonts/Inter-Regular.ttf", "fonts/Inter-Bold.ttf" }
config.font = "Inter"

-- Warm cream on cocoa, with a pink accent (the colour of a kitten's nose).
config.colors = {
    ink = "#1c1310",
    paper = "#fbf3e6",
    accent = "#f2948a",
    haze = "#a8968a",
    idle = "#dccbb8",
    disabled = "#6a5a52",
}

config.text = {
    size = 34,
    name_size = 30,
    line_height = 1.45,
}

-- Rollback (the Back button, the wheel, page up). Set to false to turn it off entirely.
config.rollback = true
-- Autosave at every menu.
config.autosave = true
-- Seconds per line while skipping.
config.skip_delay = 0.06
-- History keeps this many lines.
config.history_size = 250

-- Named positions for `show x at left`. A number is where the character's center is: 0 is the
-- left edge of the design area, 1 the right one, and the feet are on the bottom edge. A table can
-- say more, in the words of the story: pos_x and pos_y are a point of the screen, anchor_x and
-- anchor_y the point of the picture that is there, align_x and align_y both at once.
config.positions = {
    left = 0.18,
    midleft = 0.33,
    center = 0.5,
    midright = 0.67,
    right = 0.82,
    truecenter = { align_y = 0.5 },
    -- Out of sight, right beside the screen.
    offscreenleft = { pos_x = 0, anchor_x = 1 },
    offscreenright = { pos_x = 1, anchor_x = 0 },
}
config.default_position = "center"

-- The same for backgrounds, which cover the screen: `scene bg valley at left` shows the left end
-- of a picture that is wider than the screen, or of one that `scale` makes bigger.
config.background_positions = {
    center = { align_x = 0.5, align_y = 0.5 },
    left = { align_x = 0 },
    right = { align_x = 1 },
    top = { align_y = 0 },
    bottom = { align_y = 1 },
}

-- Backgrounds are scaled to cover the screen. With a number here, they are drawn in their own size
-- times that number, so a big picture shows only a part of itself.
config.background_scale = nil

-- Plain colors that `scene` and `show` know by name, without an image.
config.solids = { black = "#000000", white = "#ffffff" }

-- How big characters are drawn (their images are scaled by this), per tag; `default` for the rest.
config.sprite_scale = {
    default = 1,
    kitty = 0.62,
    fluffy = 0.85,
}

-- The scene behind the main menu.
config.menu_background = { "bg", "playroom" }

-- Transitions for `with name`. `shader` gets the old screen as `tex` and the progress in
-- params.p[0].x; `params` fill the rest (see shaders/). Add your own here.
config.transitions = {
    -- What changed before it is there at once, and the next transition starts from that.
    none = {},
    -- To a color (red, green, blue) and back. Two more numbers are the shares of the time for
    -- fading out and for the color alone: { 1, 1, 1, 0.1, 0.2 } is a white flash.
    fade = { shader = "shaders/fade.wgsl", time = 1.0, params = { 0, 0, 0 } },
    dissolve = { shader = "shaders/dissolve.wgsl", time = 0.5 },
    wiperight = { shader = "shaders/wipe.wgsl", time = 0.8, params = { 0, 0.15 } },
    wipeleft = { shader = "shaders/wipe.wgsl", time = 0.8, params = { 1, 0.15 } },
    wipedown = { shader = "shaders/wipe.wgsl", time = 0.8, params = { 2, 0.15 } },
    wipeup = { shader = "shaders/wipe.wgsl", time = 0.8, params = { 3, 0.15 } },
    -- A wipe that repeats across the screen (one more number: down).
    blinds = { shader = "shaders/wipe.wgsl", time = 1, params = { 0, 0.03, 20 } },
    swirl = { shader = "shaders/wipe.wgsl", time = 1.2, params = { 5, 0.12 } },
    -- Mode 4 dissolves along any grayscale image (darker first; mode 6 is lighter first), for example:
    -- heart = { shader = "shaders/wipe.wgsl", time = 1.0, params = { 4, 0.1 }, mask = "masks/heart.png" },
    -- Shake the picture by this much, sideways and up and down.
    hpunch = { shake = { 15, 0 }, time = 0.275 },
    vpunch = { shake = { 0, 10 }, time = 0.275 },
    -- Slide characters to their new places.
    move = { move = true, time = 0.5 },
    ease = { move = true, time = 0.5, ease = "in_out_sine" },
}
-- `moveinleft` also brings new characters in from the left, and `moveoutleft` takes those that
-- leave out there. There is one for each side, and the same with `ease`, which is softer.
for side, place in {
    left = { pos_x = 0, anchor_x = 1 },
    right = { pos_x = 1, anchor_x = 0 },
    top = { pos_y = 0, anchor_y = 1 },
    bottom = { pos_y = 1, anchor_y = 0 },
} do
    config.transitions["movein" .. side] = { move = true, time = 0.5, enter = place }
    config.transitions["moveout" .. side] = { move = true, time = 0.5, leave = place }
    config.transitions["easein" .. side] = { move = true, time = 0.5, ease = "out_sine", enter = place }
    config.transitions["easeout" .. side] = { move = true, time = 0.5, ease = "in_sine", leave = place }
end

-- Sprite sheets by image name: config.sheets["kitty walk"] = { cols = 4, rows = 2, fps = 8 }.
config.sheets = {}

-- Pictures that show one image after another, each for some seconds, and over again unless
-- `loop = false`: config.frames["kitty blink"] = { { "kitty open", 3 }, { "kitty shut", 0.15 } }.
-- With `fade`, as in { "bg fire 2", 1, fade = 0.5 }, an image appears softly over the last one.
config.frames = {}

-- The longest answer an `input` prompt takes, in characters.
config.input_length = 40

-- Looks that stand for several, for layered characters (images/<tag>/<layer>/<look>.png), per
-- tag. `default` is put on before the looks asked for:
-- config.looks.kitty = { default = "calm", calm = "eyes_open mouth_smile", cross = "brows_down mouth_frown" }
config.looks = {}

-- Side images: a portrait of the speaker at the bottom left of the text box, in the speaker's
-- current looks (`mila happy "..."` changes it even when mila is not on stage). A speaker gets
-- one when images/side <tag>.png exists (or images/side <tag> <looks>.png), or when its tag is
-- listed here, which draws its layered images/<tag>/ folder: config.side_images.kitty = true.
-- The tag is the character's `image` option, or its name.
config.side_images = {}

-- Preference defaults (players change them in Preferences).
-- Tilt parallax (game/tilt.luau): tilting a phone moves the camera up to `pixels`, backgrounds
-- by `background` of that (characters by all of it), at `degrees` of tilt; the neutral pose
-- follows the hands at `recenter` per second. Players turn it off in Preferences.
config.tilt = { pixels = 24, background = 0.5, degrees = 15, recenter = 0.4 }

config.prefs = {
    cps = 50, -- characters per second; 0 is instant
    auto_delay = 1.5, -- seconds after a line finishes, plus a little per character
    skip_unseen = false,
    skip_after_choices = false,
    transitions = true,
    rollback_side = "disable", -- touch: tapping this edge rolls back ("left", "right")
    music = 0.7,
    sound = 0.8,
    voice = 1.0,
    mute = false,
    fullscreen = false,
    self_voicing = false,
    text_scale = 1, -- dialogue text size
    solid_box = false, -- an opaque text box, for contrast
    tilt_parallax = true, -- tilting a phone or tablet moves the scene (devices with motion sensors)
}

return config
