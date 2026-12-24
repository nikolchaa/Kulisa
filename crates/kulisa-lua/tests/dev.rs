//! Game config, the error view and live reload, on a headless renderer.
//!
//! Without a GPU (or software adapter) the tests skip, unless `KULISA_REQUIRE_GPU` is set.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kulisa_lua::{Device, Game};
use kulisa_platform::Assets;
use kulisa_render::Renderer;

/// Writes `files` into a fresh game folder.
fn folder(files: &[(&str, &[u8])]) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "kulisa-dev-test-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    for (path, bytes) in files {
        write(&dir, path, bytes);
    }
    dir
}

fn write(dir: &Path, path: &str, bytes: &[u8]) {
    let p = dir.join(path);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}

fn renderer() -> Option<Renderer> {
    match pollster::block_on(Renderer::headless(64, 64)) {
        Ok(r) => Some(r),
        Err(e) if std::env::var_os("KULISA_REQUIRE_GPU").is_some() => panic!("no GPU adapter: {e}"),
        Err(e) => {
            eprintln!("skipping: {e}");
            None
        }
    }
}

fn dev_game(dir: &Path) -> Option<Game> {
    Some(Game::start(Assets::dir(dir), renderer()?, Device::default(), true))
}

fn png(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
    kulisa_render::Image::solid(w, h, rgba).encode_png().unwrap()
}

/// A storage id no other test (or run) uses.
fn unique_id(name: &str) -> String {
    format!("kulisa_test_{name}_{}", std::process::id())
}

#[test]
fn reads_the_game_config() {
    let id = unique_id("config");
    let toml = format!(
        "[game]\nid = \"{id}\"\ntitle = \"Cat Tales\"\nversion = \"2.1.0\"\n\n\
         [display]\nwidth = 1280\nheight = 720\nscale = \"fit\"\n\n[my_game]\nlives = 3\nnames = [\"a\", \"b\"]\n"
    );
    let dir = folder(&[("kulisa.toml", toml.as_bytes()), ("main.luau", b"kulisa.save.setup()")]);
    let Some(r) = renderer() else { return };
    let g = Game::new(Assets::dir(&dir), r).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(g.config().title, "Cat Tales");
    let (title, lives, name, w, mode): (String, i64, String, f32, String) = g
        .eval(
            "t",
            "local c = kulisa.config
             return c.game.title, c.my_game.lives, c.my_game.names[2], kulisa.screen.width, kulisa.screen.mode",
        )
        .unwrap();
    assert_eq!(
        (title.as_str(), lives, name.as_str(), w, mode.as_str()),
        ("Cat Tales", 3, "b", 1280.0, "fit")
    );
    assert!(g.eval::<()>("t", "kulisa.config.game.title = 'x'").is_err(), "the config is read-only");

    // `save.setup()` uses the config's id.
    g.eval::<()>("t", "kulisa.save.write('one')").unwrap();
    let saves = kulisa_platform::data_dir(&id).unwrap();
    assert!(saves.join("saves").exists(), "{}", saves.display());
    drop(g);
    let _ = std::fs::remove_dir_all(saves);

    // A broken config is an error at startup, and the game still runs with the defaults.
    let dir = folder(&[("kulisa.toml", b"[game]\ntitle = Cats"), ("main.luau", b"started = true")]);
    let Some(r) = renderer() else { return };
    let err = Game::new(Assets::dir(&dir), r).err().unwrap();
    assert!(err.starts_with("kulisa.toml:2:9:"), "{err}");
    let g = dev_game(&dir).unwrap();
    assert!(g.eval::<bool>("t", "return started").unwrap());
    assert!(g.shown_errors()[0].contains("strings need quotes"));
}

#[test]
fn error_view_shows_what_handlers_do_not_take() {
    // A failing main.luau keeps the game (with the error on screen) instead of no game.
    let dir = folder(&[("main.luau", b"local x = nil\nx.y = 1")]);
    let Some(r) = renderer() else { return };
    let mut g = Game::start(Assets::dir(&dir), r, Device::default(), false);
    assert_eq!(g.shown_errors().len(), 1);
    assert!(g.shown_errors()[0].contains("main.luau:2"), "{:?}", g.shown_errors());
    g.frame(0.016);
    g.render();
    let px = g.renderer().read_pixels().unwrap();
    assert!(px.pixels[..3].iter().all(|&c| c < 60), "the backdrop is dark: {:?}", &px.pixels[..4]);
    g.key("escape", true);
    assert!(g.shown_errors().is_empty());

    // Errors the game handles stay off the view, unless this is a development run.
    let main = b"kulisa.on('error', function(e) handled = e end)
        kulisa.on('key', function(k) if k == 'x' then error('boom') end end)";
    let dir = folder(&[("main.luau", main)]);
    let Some(r) = renderer() else { return };
    let mut g = Game::start(Assets::dir(&dir), r, Device::default(), false);
    g.key("x", true);
    assert!(g.eval::<String>("t", "return handled").unwrap().contains("boom"));
    assert!(g.shown_errors().is_empty());

    let mut g = dev_game(&dir).unwrap();
    g.key("x", true);
    assert!(g.shown_errors()[0].contains("boom"));
    // A click hides the view and goes no further.
    g.eval::<()>("t", "kulisa.on('press', function() pressed = true end)").unwrap();
    g.pressed("left");
    g.released("left");
    assert!(g.shown_errors().is_empty());
    assert!(!g.eval::<bool>("t", "return pressed == true").unwrap());
    g.pressed("left");
    assert!(g.eval::<bool>("t", "return pressed").unwrap());

    // Shift+R asks for a reload in development runs.
    g.key("shift", true);
    g.key("r", true);
    assert!(g.take_reload_request());
    assert!(!g.take_reload_request());
}

const STORY_MAIN: &[u8] = br#"
said = {}
kulisa.on("say", function(l) table.insert(said, l.text) end)
kulisa.on("restore", function() table.insert(said, "restore") end)
kulisa.story.load()
kulisa.story.start()
"#;

#[test]
fn text_without_a_font_is_an_error_to_read() {
    let ui = b"kulisa.ui.screen('hud', function() return kulisa.ui.text{ text = 'Hi' } end)\nkulisa.ui.show('hud')";
    for main in [&b"kulisa.text{ text = '' }\nkulisa.text{ text = 'Hi' }"[..], ui] {
        let dir = folder(&[("main.luau", main)]);
        let Some(mut g) = dev_game(&dir) else { return };
        g.frame(0.016);
        g.render();
        let errors = g.shown_errors();
        assert!(errors[0].contains("load_font") && errors[0].contains("main.luau:2"), "{errors:?}");
    }
}

#[test]
fn reloads_stories_in_place() {
    let dir = folder(&[
        ("main.luau", STORY_MAIN),
        ("story.kulisa", b"label start:\n    \"One.\"\n    \"Two.\"\n    \"Three.\"\n"),
    ]);
    let Some(mut g) = dev_game(&dir) else { return };
    g.eval::<()>("t", "kulisa.story.next()").unwrap();
    // A line above the current one changes and a new one appears; the story stays on "Two.".
    write(&dir, "story.kulisa", b"label start:\n    \"Uno.\"\n    \"Zero.\"\n    \"Two.\"\n    \"Three!\"\n");
    assert!(!g.reload(&["story.kulisa".into()]));
    g.eval::<()>("t", "kulisa.story.next()").unwrap();
    let said: Vec<String> = g.eval("t", "return said").unwrap();
    assert_eq!(said, ["One.", "Two.", "restore", "Two.", "Three!"]);

    // A broken story keeps the old one and shows the error.
    write(&dir, "story.kulisa", b"label start:\n    jump\n");
    assert!(!g.reload(&["story.kulisa".into()]));
    assert!(g.shown_errors()[0].contains("story.kulisa:2"), "{:?}", g.shown_errors());
}

#[test]
fn a_luau_mistake_in_an_edit_keeps_the_running_story() {
    let story = |line: &str| format!("label start:\n    \"One.\"\n    {line}\n    \"Gold: [gold].\"\n");
    let dir = folder(&[("main.luau", STORY_MAIN), ("story.kulisa", story("$ gold = 5").as_bytes())]);
    let Some(mut g) = dev_game(&dir) else { return };
    // The broken version has more code before the line the story runs next.
    let broken = format!("define a = 1\ndefine b = 2\n\n{}", story("$ gold = 5 +"));
    write(&dir, "story.kulisa", broken.as_bytes());
    assert!(!g.reload(&["story.kulisa".into()]));
    let shown = &g.shown_errors()[0];
    assert!(shown.contains("story.kulisa:6:7: error: Luau:"), "{shown}");
    assert!(
        shown.ends_with("\n6 |     $ gold = 5 +\n  |       ^"),
        "the story's line, not just its code: {shown}"
    );
    g.eval::<()>("t", "kulisa.story.next()").unwrap();
    let said: Vec<String> = g.eval("t", "return said").unwrap();
    assert_eq!(said, ["One.", "Gold: 5."]);
}

#[test]
fn reloads_images_and_shaders_in_place() {
    let dir = folder(&[
        ("main.luau", b"img = kulisa.load_image('a.png'); sh = kulisa.load_shader('s.wgsl')"),
        ("a.png", &png(4, 4, [255, 0, 0, 255])),
        ("s.wgsl", b"fn fragment(in: VertexOut) -> vec4<f32> { return in.color; }"),
    ]);
    let Some(mut g) = dev_game(&dir) else { return };
    write(&dir, "a.png", &png(4, 4, [0, 255, 0, 255]));
    write(&dir, "s.wgsl", b"fn fragment(in: VertexOut) -> vec4<f32> { return vec4(1.0); }");
    assert!(!g.reload(&["a.png".into(), "s.wgsl".into()]));
    assert!(g.shown_errors().is_empty());

    write(&dir, "s.wgsl", b"fn fragment(in: VertexOut) -> vec4<f32> { return nope; }");
    assert!(!g.reload(&["s.wgsl".into()]));
    assert!(g.shown_errors()[0].contains("s.wgsl"), "{:?}", g.shown_errors());
    // Files the game never loaded change nothing. Luau needs a restart, and so does an image
    // of another size: scripts laid the game out around the old one.
    assert!(!g.reload(&["other.png".into()]));
    assert!(g.reload(&["main.luau".into()]));
    write(&dir, "a.png", &png(8, 2, [0, 255, 0, 255]));
    assert!(g.reload(&["a.png".into()]));
}

#[test]
fn restarts_keep_the_story_line() {
    let id = unique_id("restart");
    let main = format!(
        "{}\nkulisa.save.setup{{ id = '{id}' }}\nkulisa.on('reload', function(slot) reloaded = slot; if slot then kulisa.save.load(slot) end end)",
        std::str::from_utf8(STORY_MAIN).unwrap()
    );
    let dir = folder(&[
        ("main.luau", main.as_bytes()),
        ("story.kulisa", b"label start:\n    $ n = 1\n    \"One.\"\n    $ n = 2\n    \"Two.\"\n"),
    ]);
    let Some(mut g) = dev_game(&dir) else { return };
    g.eval::<()>("t", "kulisa.story.next()").unwrap();
    assert!(g.save_for_restart());
    drop(g);

    let mut g = dev_game(&dir).unwrap();
    g.restarted(true);
    let (slot, n, slots): (String, i64, usize) =
        g.eval("t", "return reloaded, kulisa.story.vars().n, #kulisa.save.list()").unwrap();
    assert_eq!((slot.as_str(), n, slots), ("_reload", 2, 0), "the reload slot is hidden from the list");
    let said: Vec<String> = g.eval("t", "return said").unwrap();
    assert_eq!(said, ["One.", "restore", "Two."]);
    drop(g);
    let _ = std::fs::remove_dir_all(kulisa_platform::data_dir(&id).unwrap());
}

/// With `KULISA_SHOTS=<dir>`, saves the error view at 1280x720 as `<dir>/error_view.png`.
#[test]
fn error_view_shot() {
    let Some(shots) = std::env::var_os("KULISA_SHOTS") else { return };
    let main = b"kulisa.screen.clear = '#3a6ea5'\nlocal t = {}\nprint(t.a.b)";
    let dir = folder(&[("main.luau", main)]);
    let r = pollster::block_on(Renderer::headless(1280, 720)).unwrap();
    let mut g = Game::start(Assets::dir(&dir), r, Device::default(), true);
    g.show_error(
        "story/day1.kulisa:12:5: unknown character `bob` (define it with `define bob = Character(...)`)",
    );
    g.frame(0.016);
    g.render();
    let img = g.renderer().read_pixels().unwrap();
    std::fs::create_dir_all(&shots).unwrap();
    std::fs::write(Path::new(&shots).join("error_view.png"), img.encode_png().unwrap()).unwrap();
}

#[test]
fn quality_tiers() {
    let main = b"kulisa.on('quality', function(t) changed = t end)";
    let dir = folder(&[("main.luau", main), ("kulisa.toml", b"[quality]\ntier = \"high\"")]);
    let Some(mut g) = dev_game(&dir) else { return };
    let (tier, auto, detected): (String, bool, String) =
        g.eval("t", "local q = kulisa.quality; return q.tier, q.auto, q.detected").unwrap();
    assert_eq!((tier.as_str(), auto), ("high", false), "kulisa.toml chose the tier");
    assert!(["low", "medium", "high"].contains(&detected.as_str()));
    g.frame(0.016);
    assert!(g.eval::<bool>("t", "return changed == nil").unwrap(), "the startup tier is not a change");

    g.eval::<()>("t", "kulisa.quality.tier = 'low'").unwrap();
    g.frame(0.016);
    assert_eq!(g.eval::<String>("t", "return changed").unwrap(), "low");
    g.eval::<()>("t", "kulisa.quality.render_scale = 0.5").unwrap();
    assert_eq!(g.eval::<f32>("t", "return kulisa.quality.render_scale").unwrap(), 0.5);
    g.eval::<()>("t", "kulisa.quality.render_scale = nil; kulisa.quality.tier = 'auto'").unwrap();
    assert!(g.eval::<bool>("t", "return kulisa.quality.auto and kulisa.quality.render_scale == 1").unwrap());
    let err = g.eval::<()>("t", "kulisa.quality.tier = 'ultra'").unwrap_err();
    assert!(err.contains("\"auto\", \"low\""), "{err}");
}

/// Uses every option of every function and every property of every widget once, so that none is
/// missing from the lists that development runs check.
const ALL_OPTIONS: &str = r##"
local function f() end
local ui = kulisa.ui
local image, shader = kulisa.load_image("a.png"), kulisa.load_shader("s.wgsl")
kulisa.load_font("Inter-Regular.ttf")
local profile = { width = 64, height = 64, scale = "fit", aspect = { "1:2", "2:1" }, orientation = "any" }
kulisa.display({
    width = 64, height = 64, scale = "fit", aspect = { "1:2", "2:1" }, orientation = "any",
    phone = profile, tablet = profile, desktop = profile, _mine = 1,
})
local node = kulisa.sprite({ image = image })
kulisa.layer({
    effects = { { shader = shader, params = { 1 }, mask = image, input = "source", scale = 0.5 } },
})
node:tween({ x = 1 }, { time = 1, delay = 1, ease = "linear", yoyo = true, ["repeat"] = 2 })
kulisa.screen:freeze()
kulisa.screen:transition({ shader = shader, time = 1, ease = "linear", mask = image, params = { 1 } })
kulisa.frames(node, { cols = 1, rows = 1, from = 1, to = 1, fps = 1, loop = false })
local steps = { { props = { x = 1 }, time = 0, ease = "linear" } }
kulisa.animate(node, { steps = steps, times = 1 }, { instant = true })
kulisa.animate({ x = 0 }, { steps = { steps, { props = { at = "a" }, time = 0 } } }, {
    instant = true, on_move = f, place = function() return {} end,
})
kulisa.particles({ capacity = 10, warm_up = 1 }):set({
    image = image, rate = 1, emitting = true, emitter = { 0, 0 }, shape = "rect", width = 1, height = 1, radius = 1,
    shape_angle = 1, direction = 1, spread = 1, speed = 1, life = 1, scale = 1, spin = 1, rotation = 1,
    tints = { "#ffffff" }, gravity = { 0, 1 }, drag = 1, wander = 1, size = 1, colors = { "#ffffff" },
    fade = 0.1, frames = { 1, 1 }, animate = true, stretch = 1, time_scale = 1, seed = 1,
})
kulisa.mesh({ cols = 1, rows = 1, width = 1, height = 1 }):set_geometry({
    positions = { 0, 0, 1, 0, 1, 1 }, uvs = { 0, 0, 1, 0, 1, 1 }, indices = { 1, 2, 3 },
    colors = { 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1 }, data = { 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0 },
})
kulisa.drag(node, {
    on_start = f, on_move = f, on_drop = f, on_reject = f, on_click = f, on_end = f, tag = "a",
    home = "always", bounds = { 0, 0, 64, 64 }, axis = "x", lift = true, snap_time = 1,
    rect = { 0, 0, 1, 1 }, alpha = 0.5, enabled = true,
})
kulisa.drop_zone(node, {
    on_enter = f, on_leave = f, on_drop = f, on_reject = f, accept = "a", snap = { x = 0, y = 0 },
    by = "center", capacity = 1, polygon = { 0, 0, 1, 0, 1, 1 }, enabled = true,
})
kulisa.hotspot(node, {
    on_click = f, on_press = f, on_release = f, on_enter = f, on_leave = f, priority = 1,
    block = true, cursor = "pointer", enabled = true,
})
kulisa.pick(0, 0, { root = node, alpha = 0.5, filter = f })
kulisa.pick_all(0, 0, { root = node, alpha = 0.5 })
kulisa.audio.play("music", "a.wav", { loop = true, volume = 1, fade = 1, crossfade = 1, rate = 1, pan = 0 })
kulisa.speech.say("Hi", { interrupt = true, volume = 1, language = "en" })
kulisa.input.start_text({ id = "field" })
kulisa.input.start_text({ rect = { 0, 0, 1, 1 } })
kulisa.input.stop_text()
kulisa.state.register("mine", { save = f, load = f })
kulisa.save.setup({ id = ID, version = 1 })
kulisa.story.load()
kulisa.story.upcoming({ label = "start", ops = 10 })
kulisa.story.start()
kulisa.save.write("one", { title = "One", data = { 1 }, thumbnail = kulisa.screen:capture(16, 9) })

-- Every widget takes these, and the looks also for each state.
local function widget(own)
    local t = {
        visible = true, key = "k", id = "field", width = 1, height = 1, grow = 1, min_width = 1,
        min_height = 1, max_width = 1, max_height = 1, padding = 1, margin = 1, gap = 1, align = "center",
        justify = "center", anchor = "center", x = 1, y = 1, selected = true, disabled = false,
        autofocus = true, on_click = f, on_change = f, on_press = f, on_drag = f, block = true,
        clip = true, cursor = "pointer", _mine = 1,
    }
    for _, state in { "", "hover_", "pressed_", "selected_", "disabled_" } do
        for _, name in { "background", "image", "bar", "thumb" } do
            t[state .. name] = { image = image, tint = "#ffffff" }
        end
        t[state .. "tint"], t[state .. "color"], t[state .. "opacity"] = "#ffffff", "#ffffff", 1
        t[state .. "slice"], t[state .. "slice_scale"] = 1, 1
    end
    for k, v in own or {} do
        t[k] = v
    end
    return t
end
ui.screen("all", function()
    return ui.box(widget({
        layout = "column",
        ui.row(widget()), ui.column(widget()), ui.grid(widget({ columns = 2 })), ui.spacer(widget()),
        ui.button(widget({ layout = "row" })), ui.image(widget()), ui.node(widget({ node = node })),
        ui.text(widget({ text = "Hi", size = 10, font = "Inter", line_height = 1, cps = 10, fade = 1 })),
        ui.text("Hi", { size = 10 }),
        ui.slider(widget({ value = 1, min = 0, max = 2, step = 1, vertical = true, thumb_size = 1 })),
        ui.scroll(widget({ direction = "horizontal", start = "end" })),
        ui.input(widget({
            value = ui.signal(""), placeholder = "Name", max_length = 3, password = true, edit = true,
            on_submit = f, size = 10, font = "Inter", placeholder_color = "#ffffff",
        })),
    }))
end, { z = 1, modal = false, nav = true, area = "screen" })
ui.show("all")
finished = true
"##;

const FONT: &[u8] = include_bytes!("../../../demos/smoke/fonts/Inter-Regular.ttf");
const SHADER: &[u8] = b"fn fragment(in: VertexOut) -> vec4<f32> { return in.color; }";
const SOUND: &[u8] = include_bytes!("../../../demos/smoke/audio/blip.wav");

#[test]
fn development_runs_know_every_option() {
    let id = unique_id("options");
    let main = ALL_OPTIONS.replace("ID", &format!("'{id}'"));
    let toml = b"[game]\ntitle = \"Cats\"\nmy_own = 1\n[window]\nsize = [64, 64]\n[my_game]\nwidth = 3\n";
    let dir = folder(&[
        ("main.luau", main.as_bytes()),
        ("kulisa.toml", toml),
        ("story.kulisa", b"define mia = Character('Mia', { image = 'mia', what_bold = true })\nlabel start:\n    mia \"Hi.\"\n"),
        ("a.png", &png(4, 4, [255, 0, 0, 255])),
        ("a.wav", SOUND),
        ("s.wgsl", SHADER),
        ("Inter-Regular.ttf", FONT),
    ]);
    let Some(mut g) = dev_game(&dir) else { return };
    g.frame(0.016);
    g.render();
    assert_eq!(g.shown_errors(), [""; 0]);
    assert!(g.eval::<bool>("t", "return finished").unwrap());
    drop(g);
    let _ = std::fs::remove_dir_all(kulisa_platform::data_dir(&id).unwrap());
}

#[test]
fn misspelled_options_show_while_you_develop() {
    let main = r##"kulisa.load_font("Inter-Regular.ttf")
kulisa.on("error", function(e) handled = e end)
node = kulisa.sprite({ width = 10, height = 10 })
node:tween({ x = 1 }, { duration = 2 })
kulisa.audio.play("music", "a.wav", { volume = 0, Loop = true })
kulisa.ui.screen("menu", function()
    return kulisa.ui.button({
        colour = "#ffffff", hover_backgroud = "#ffffff", text = "Start",
        background = { image = "a.png", tnit = "#ffffff" },
        require("ui/label")({ text = "Hi", titel = 1 }),
    })
end)
kulisa.story.load()
"##;
    let story = "define mia = Character('Mia', { colour = '#ffffff', imgae = 'mia', mine = 1 })\n\
                 label start:\n    $ node:tween({ x = 1 }, { tiem = 1 })\n    \"Hi.\"\n";
    let who = "kulisa.on('say', function(line) print(line.who and line.who.color) end)";
    let dir = folder(&[
        ("main.luau", main.as_bytes()),
        ("ui/box.luau", who.as_bytes()),
        ("ui/label.luau", b"return function(opts)\n    return kulisa.ui.text(opts)\nend"),
        ("story.kulisa", story.as_bytes()),
        ("kulisa.toml", b"[game]\ntitel = \"Cats\"\nmine = 1\n[dispaly]\nwidth = 64\n[mine]\nwidht = 1\n"),
        ("a.png", &png(4, 4, [255, 0, 0, 255])),
        ("a.wav", SOUND),
        ("Inter-Regular.ttf", FONT),
    ]);
    // Hides the view, which holds six messages, for the next ones.
    let shown = |g: &mut Game| {
        let shown = g.shown_errors();
        g.key("escape", true);
        shown
    };
    let Some(mut g) = dev_game(&dir) else { return };
    assert_eq!(
        shown(&mut g),
        [
            "kulisa.toml: nothing reads `dispaly`; did you mean `display`?",
            "kulisa.toml: nothing reads `game.titel`; did you mean `game.title`?",
            "main.luau:4: a tween has no option `duration`; it takes time, delay, ease, yoyo, repeat",
            "main.luau:5: kulisa.audio.play has no option `Loop`; did you mean `loop`?",
        ]
    );
    g.eval::<()>("t", "kulisa.story.start()").unwrap();
    assert_eq!(
        shown(&mut g),
        [
            "story.kulisa:1: nothing reads the option `colour`; did you mean `color`?",
            "story.kulisa:1: nothing reads the option `imgae`; did you mean `image`?",
            "story.kulisa:3: a tween has no option `tiem`; did you mean `time`?",
        ]
    );
    g.eval::<()>("t", "kulisa.ui.show('menu')").unwrap();
    g.frame(0.016);
    assert_eq!(
        shown(&mut g),
        [
            "ui/label.luau:2: kulisa.ui.text has no property `titel` (called from main.luau:10)",
            "main.luau:7: kulisa.ui.button has no property `colour`; did you mean `color`?",
            "main.luau:7: kulisa.ui.button has no property `hover_backgroud`; did you mean `hover_background`?",
            "main.luau:7: kulisa.ui.button has no property `text`; kulisa.ui.text takes it",
            "main.luau:7: `background` of kulisa.ui.button has no option `tnit`; did you mean `tint`?",
        ]
    );

    // Each shows once, however often its line runs, and stops nothing.
    g.eval::<()>("t", "kulisa.ui.hide('menu')").unwrap();
    g.frame(0.016);
    g.eval::<()>("t", "kulisa.ui.show('menu')").unwrap();
    g.frame(0.016);
    assert_eq!(shown(&mut g), [""; 0]);
    assert!(g.eval::<bool>("t", "return handled == nil and node:exists()").unwrap());

    // After an edit, what is still wrong shows again.
    write(&dir, "story.kulisa", story.replace("imgae", "image").as_bytes());
    assert!(!g.reload(&["story.kulisa".into()]));
    assert_eq!(shown(&mut g), ["story.kulisa:1: nothing reads the option `colour`; did you mean `color`?"]);

    // Players never see any of it.
    let mut g = Game::start(Assets::dir(&dir), renderer().unwrap(), Device::default(), false);
    g.eval::<()>("t", "kulisa.story.start() kulisa.ui.show('menu')").unwrap();
    g.frame(0.016);
    assert_eq!(shown(&mut g), [""; 0]);
}

#[test]
fn steps_that_nothing_plays_show_while_you_develop() {
    let old = "kulisa.on('stage', function(e) kind = e.kind end) -- moves nothing\nkulisa.story.load()\n";
    let story =
        "transform hop:\n    y -9 over 1\nlabel start:\n    show mila\n    animate mila hop\n    \"Hi.\"\n";
    let dir = folder(&[("main.luau", old.as_bytes()), ("b.kulisa", story.as_bytes())]);
    let Some(g) = dev_game(&dir) else { return };
    // `animate` is older than steps.
    assert_eq!(g.shown_errors(), [""; 0]);
    let walks =
        "label b:\n    pass\nlabel a:\n    show mila at hop\n    show mila:\n        x 1\n    \"Hi.\"\n";
    write(&dir, "a.kulisa", walks.as_bytes());
    let g = dev_game(&dir).unwrap();
    let told = "a.kulisa:4: the scripts of this game play no steps; see https://nikolchaa.github.io/Kulisa/story/movement/#when-nothing-moves";
    assert_eq!(g.shown_errors(), [told]);
    write(&dir, "main.luau", old.replace("e.kind", "e.moves").as_bytes());
    assert_eq!(dev_game(&dir).unwrap().shown_errors(), [""; 0]);
}

#[test]
fn broken_tags_show_while_you_develop() {
    let main = r##"kulisa.load_font("Inter-Regular.ttf")
line = ""
kulisa.on("say", function(l) line = l.text; kulisa.ui.show("box") end)
kulisa.on("menu", function(items) line = "> " .. items[1].text; kulisa.ui.show("box") end)
kulisa.ui.screen("box", function() return kulisa.ui.text({ text = line }) end)
kulisa.story.load()
"##;
    let story = "default c = 'pink'\nlabel start:\n    \"Fine.\"\n    \"Hello {b}[c].\"\n    \"{color=[c]}Hi.{/color}\"\n    menu:\n        \"{color=[c]}Go{/color}\":\n            \"[sound] {ring=2}Hm.\"\n";
    let dir = folder(&[
        ("main.luau", main.as_bytes()),
        ("game/sounds.luau", b"return function(text) return (text:gsub('{ring=(%d)}', '')) end"),
        ("story.kulisa", story.as_bytes()),
        ("Inter-Regular.ttf", FONT),
    ]);
    let Some(mut g) = dev_game(&dir) else { return };
    // Before any line shows, with its place. A tag that a script knows is no mistake.
    let broken = "story.kulisa:4:12: error: `{b}` is never closed with `{/b}`\n  |\n4 |     \"Hello {b}[c].\"\n  |            ^";
    assert_eq!(g.shown_errors(), [broken]);
    g.eval::<()>("t", "kulisa.story.start()").unwrap();
    g.frame(0.016);
    assert_eq!(g.shown_errors().len(), 1);
    // It shows once, also with the value in it, and what only running tells when the line shows.
    g.eval::<()>("t", "kulisa.story.next()").unwrap();
    g.frame(0.016);
    assert_eq!(g.shown_errors(), [broken]);
    g.eval::<()>("t", "kulisa.story.next()").unwrap();
    g.frame(0.016);
    let color = "story.kulisa:5: `pink` is not a color; use `#rgb`, `#rrggbb` or `#rrggbbaa`, in the text \"{color=pink}Hi.{/color}\"";
    assert_eq!(g.shown_errors(), [broken, color]);
    g.eval::<()>("t", "kulisa.story.next()").unwrap();
    g.frame(0.016);
    let choice = &g.shown_errors()[2];
    assert!(choice.starts_with("story.kulisa:6: `pink` is not a color"), "{choice}");
    assert!(choice.ends_with("in the text \"> {color=pink}Go{/color}\""), "{choice}");
    g.eval::<()>("t", "kulisa.story.rollback()").unwrap();
    // Also from a signal.
    g.eval::<()>("t", "s = kulisa.ui.signal('Hi') kulisa.ui.screen('late', function() return kulisa.ui.text({ text = s }) end) kulisa.ui.show('late')").unwrap();
    g.frame(0.016);
    g.eval::<()>("t", "s:set('Oh {i}no')").unwrap();
    g.frame(0.016);
    assert_eq!(g.shown_errors()[3..], ["`{i}` is never closed with `{/i}`, in the text \"Oh {i}no\""]);

    // After an edit, only what is still wrong shows.
    write(&dir, "story.kulisa", story.replace("[c].", "[c]{/b}.").as_bytes());
    assert!(!g.reload(&["story.kulisa".into()]));
    assert_eq!(g.shown_errors(), [color]);
    write(&dir, "story.kulisa", story.replace("[c].", "[c]{/b}.").replace("[c]", "#fff").as_bytes());
    assert!(!g.reload(&["story.kulisa".into()]));
    assert_eq!(g.shown_errors(), [""; 0]);

    // Players get the game as it is.
    write(&dir, "story.kulisa", story.as_bytes());
    let mut g = Game::start(Assets::dir(&dir), renderer().unwrap(), Device::default(), false);
    g.eval::<()>("t", "kulisa.story.start() kulisa.story.next()").unwrap();
    g.frame(0.016);
    assert_eq!(g.shown_errors(), [""; 0]);
    assert_eq!(g.eval::<String>("t", "return line").unwrap(), "Hello {b}pink.");
}
