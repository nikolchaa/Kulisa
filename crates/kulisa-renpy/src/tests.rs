use super::*;

const SCRIPT: &str = r##"# The script of the game.

define e = Character("Eileen", color="#c8ffc8", image="eileen")
define narrator_voice = Character(None, kind=nvl)
define audio.theme = "music/theme.ogg"
default points = 0
default met = False

image bg park = "backgrounds/park_day.jpg"
image eileen wave:
    "eileen happy.png"
    pause 0.5
    repeat

screen hud():
    text "[points]"

init python:
    def helper():
        return 1

label start:
    scene bg park
    with fade
    play music theme fadein 2.0
    show eileen happy at right with dissolve
    e "Hi! You must be new here." # a comment
    e concerned "{b}Careful{/b}, the path is {i}steep{/i}.{w} Really."
    extend " Very steep."
    "Sam" "I'll be fine, [player_name!t]."
    $ points += 1
    $ met = True
    $ renpy.pause(0.5)
    window hide
    menu:
        e "Where to?"
        "The lake" if points > 0:
            jump lake
        "The hill":
            $ points -= 1
            call hill from _call_hill
        "Stay" if 'x' in inventory:
            pass
    if points >= 1 and not met:
        e "Nice."
    elif points == 0:
        e "Hm."
    else:
        $ inventory.append("rock")
    while points < 3:
        $ points += 1
    hide eileen with moveoutright
    stop music fadeout 1.0
    return

label lake:
    scene bg lake with Dissolve(1.0)
    play sound "sfx/splash.ogg"
    voice "voice/e001.ogg"
    e -happy @ cold "The water is cold."
    with vpunch
    pause 1.0
    jump start

label hill:
    python:
        points += 2
        visited_hill = True
    return
"##;

fn converter() -> Converter {
    let files = ["music/theme.ogg", "audio/sfx/splash.ogg", "voice/e001.ogg"].map(String::from);
    let mut c = Converter::new(files.into_iter().collect());
    c.prescan(SCRIPT);
    c
}

#[test]
fn converts_a_script() {
    let mut c = converter();
    let out = c.convert("script.rpy", SCRIPT);
    let expected = r##"# The script of the game.
define e = Character("Eileen", { color = "#c8ffc8", image = "eileen" })
define narrator_voice = Character("", { kind = nvl })
default points = 0
default met = false
# Ren'Py: init python:
#    def helper():
#        return 1

label start:
    scene bg park
    with fade
    play music "music/theme.ogg" fadein 2
    show eileen happy at right with dissolve
    e "Hi! You must be new here."
    e concerned "{b}Careful{/b}, the path is {i}steep{/i}.{w=0.5} Really."
    e " Very steep."
    speaker_sam "I'll be fine, [player_name]."
    $ points += 1
    $ met = true
    pause 0.5
    menu:
        e "Where to?"
        "The lake" if points > 0:
            jump lake
        "The hill":
            $ points -= 1
            call hill
        "Stay" if renpy_in("x", inventory):
            pass
    if points >= 1 and not met:
        e "Nice."
    elif points == 0:
        e "Hm."
    else:
        # Ren'Py: $ inventory.append("rock")
        pass
    # Ren'Py: while points < 3:
    #    $ points += 1
    hide eileen with moveoutright
    stop music fadeout 1
    return

label lake:
    scene bg lake with dissolve_1
    play sound "audio/sfx/splash.ogg"
    play voice "voice/e001.ogg"
    e -happy @ cold "The water is cold."
    with vpunch
    pause 1
    jump start

label hill:
    lua:
        points += 2
        visited_hill = true
    return
"##;
    assert_eq!(out, expected);
    assert_eq!(
        c.speakers_file().unwrap(),
        "# Speakers the Ren'Py script named with strings.\ndefine speaker_sam = Character(\"Sam\")\n"
    );
    let images: Vec<(&str, &str, usize)> = c.images.iter().map(|(n, p, _, l)| (&**n, &**p, *l)).collect();
    assert_eq!(images, [("bg park", "backgrounds/park_day.jpg", 9), ("eileen wave", "eileen happy.png", 10)]);
    assert_eq!(c.transitions["dissolve_1"], "{ shader = \"shaders/dissolve.wgsl\", time = 1 }");
    assert_eq!(
        c.audio.iter().collect::<Vec<_>>(),
        ["audio/sfx/splash.ogg", "music/theme.ogg", "voice/e001.ogg"]
    );

    // The result compiles as a Kulisa story.
    let speakers = c.speakers_file().unwrap();
    let program = kulisa_story::compile(&[("script.kulisa", &out), ("speakers.kulisa", &speakers)]);
    assert!(program.is_ok(), "{}", program.err().unwrap());

    let notes: Vec<String> = c.notes.iter().map(|n| format!("{}: {}", n.line, n.message)).collect();
    for expected in [
        "15: screen `hud` was left out",
        "18: Python code is not converted",
        "28: `{w}` (wait for a click)",
        "29: `extend` became a new line",
        "34: `window hide` was dropped",
        "49: `$` line not converted",
        "50: `while` loops are not converted",
    ] {
        assert!(notes.iter().any(|n| n.starts_with(expected)), "missing note `{expected}` in {notes:#?}");
    }
}

#[test]
fn reads_game_info() {
    let mut c = Converter::default();
    c.prescan("define config.name = _(\"Lake Days\")\ndefine config.version = \"1.2\"\n");
    c.prescan("init python:\n    gui.init(1280, 720)\n");
    assert_eq!(c.info.title.as_deref(), Some("Lake Days"));
    assert_eq!(c.info.version.as_deref(), Some("1.2"));
    assert_eq!(c.info.size, Some((1280, 720)));
}

#[test]
fn logical_lines_join_brackets_and_strip_comments() {
    let src = "define e = Character(\n    \"Eileen\",  # name\n    color=\"#fff\")\n\ne \"a # not a comment\" # comment\n\"\"\"Long\ntext\"\"\"\n";
    let lines = logical_lines(src);
    assert_eq!(lines[0].text, "define e = Character( \"Eileen\", color=\"#fff\")");
    assert_eq!(lines[1].text, "e \"a # not a comment\"");
    assert_eq!((lines[2].no, lines[2].text.as_str()), (6, "\"\"\"Long\ntext\"\"\""));
}

#[test]
fn empty_blocks_get_pass_and_menus_need_choices() {
    let mut c = Converter::default();
    let out = c.convert("t.rpy", "label start:\n    window show\n    menu:\n        \"Only text\"\n");
    assert_eq!(out, "label start:\n    # Ren'Py: menu:\n    pass\n");
}

#[test]
fn movie_cutscenes_become_movie_lines() {
    let mut c = Converter::default();
    c.files.insert("intro.webm".to_string());
    let story = c.convert(
        "script.rpy",
        "label start:\n    $ renpy.movie_cutscene(\"intro.webm\")\n    $ renpy.movie_cutscene(\"gone.mp4\")\n    return\n",
    );
    assert!(story.contains("movie \"intro.webm\""), "{story}");
    assert!(story.contains("movie \"gone.mp4\""), "{story}");
    assert!(c.audio.contains("intro.webm"), "the file comes along");
    let notes: Vec<&str> = c.notes.iter().map(|n| n.message.as_str()).collect();
    assert!(notes.iter().any(|n| n.contains("ffmpeg -i intro.webm")), "{notes:?}");
    assert!(notes.iter().any(|n| n.contains("`gone.mp4` was not found")), "{notes:?}");
}

fn notes(c: &Converter) -> Vec<String> {
    c.notes.iter().map(|n| format!("{}: {}", n.line, n.message)).collect()
}

fn has_note(c: &Converter, part: &str) {
    assert!(notes(c).iter().any(|n| n.contains(part)), "no note with `{part}` in {:#?}", notes(c));
}

#[test]
fn labels_run_on_into_the_next_one() {
    // A byte order mark, a comment at the left edge right after the label, and a label that
    // ends without a jump: Ren'Py runs on into the next label.
    let mut c = Converter::default();
    let out = c.convert(
        "t.rpy",
        "\u{feff}label start:\n# the start\n    \"One.\"\n\nlabel two:\n    \"Two.\"\n    jump three\n\nlabel three:\n    return\n",
    );
    assert_eq!(
        out,
        "label start:\n    # the start\n    \"One.\"\n    jump two\n\nlabel two:\n    \"Two.\"\n    jump three\n\nlabel three:\n    return\n"
    );
}

#[test]
fn inner_labels_and_named_menus_become_labels() {
    let mut c = Converter::default();
    let out = c.convert(
        "t.rpy",
        "label start:\n    \"Before.\"\n    menu ask:\n        \"Again\":\n            jump ask\n        \"Go\":\n            pass\n    label inner:\n        \"Inside.\"\n    \"After.\"\n",
    );
    assert_eq!(
        out,
        "label start:\n    \"Before.\"\n    jump ask\n\nlabel ask:\n    menu:\n        \"Again\":\n            jump ask\n        \"Go\":\n            pass\n    jump inner\n\nlabel inner:\n    \"Inside.\"\n    \"After.\"\n"
    );
    let program = kulisa_story::compile(&[("t.kulisa", &out)]);
    assert!(program.is_ok(), "{}", program.err().unwrap());
}

#[test]
fn blocks_of_statements_the_game_defines_are_converted() {
    let mut c = Converter::default();
    let out = c.convert(
        "t.rpy",
        "showcase intro:\n    define guide = Character(\"Guide\")\n\nlabel start:\n    showcase:\n        guide \"Look.\"\n    showcase:\n        guide \"Again.\"\n",
    );
    assert_eq!(
        out,
        "define guide = Character(\"Guide\")\n\nlabel start:\n    guide \"Look.\"\n    guide \"Again.\"\n"
    );
    has_note(&c, "`showcase` is not a Ren'Py statement");
    has_note(&c, "(3 times; this is the first)");
}

#[test]
fn speakers_without_a_define_get_one() {
    let mut c = Converter::default();
    let script = "define base = Character(_(\"Robin\"), color=\"#fff\")\ndefine echo = Character(kind=base, what_italic=True)\ndefine menu = custom_menu\ndefine fancy = Character(\"Fancy\", what_outlines=[(1, \"#000\", 0, 0)], callback=beep(1))\n\nlabel start:\n    echo \"Hi.\"\n    fancy \"Hello.\"\n    $ guide = base\n    guide \"Who am I?\"\n";
    c.prescan(script);
    let out = c.convert("t.rpy", script);
    assert!(out.contains("define echo = Character(base.name, { kind = base, what_italic = true })"), "{out}");
    assert!(out.contains("# Ren'Py: define menu = custom_menu"), "{out}");
    let speakers = c.speakers_file().unwrap();
    assert!(speakers.contains("define fancy = Character(\"Fancy\")"), "{speakers}");
    assert!(speakers.contains("define guide = Character(\"guide\")"), "{speakers}");
    has_note(&c, "`menu` is a Kulisa statement keyword");
    has_note(&c, "speaker `guide` has no `define`");
    let program = kulisa_story::compile(&[("t.kulisa", &out), ("speakers.kulisa", &speakers)]);
    assert!(program.is_ok(), "{}", program.err().unwrap());
}

#[test]
fn init_python_constants_become_defines() {
    let mut c = Converter::default();
    let script = "default shelf = { HOME: 1 }\ninit python:\n    HOME = 'home'\n    guide = Character('Guide')\n    def helper():\n        pass\n    if HOME:\n        AWAY = 'away'\ninit python hide:\n    secret = 1\n";
    c.prescan(script);
    let out = c.convert("t.rpy", script);
    assert!(
        out.contains("\ndefine HOME = \"home\"\ndefine guide = Character(\"Guide\")\n#    def helper():"),
        "{out}"
    );
    assert!(out.contains("#        AWAY = 'away'"), "{out}");
    assert!(out.contains("#    secret = 1"), "{out}");
    assert!(out.contains("default shelf = { [HOME] = 1 }"), "{out}");
    has_note(&c, "2 assignments became `define`s; the other 4 lines are Python");
}

#[test]
fn bindings_that_need_left_out_names_are_left_out() {
    let mut stories = vec![
        ("story/a.kulisa".to_string(), "default today = calendar.day\ndefine first = today.first\ndefine fine = missing\ndefine keyed = { [SLOT] = 1 }\ndefine ok = string.upper(\"x\")\n".to_string()),
        ("story/b.kulisa".to_string(), "# Ren'Py: default calendar = Calendar()\n".to_string()),
    ];
    let mut notes = Vec::new();
    drop_unresolved(&mut stories, &mut notes);
    assert_eq!(
        stories[0].1,
        "# Ren'Py: default today = calendar.day\n# Ren'Py: define first = today.first\ndefine fine = missing\n# Ren'Py: define keyed = { [SLOT] = 1 }\ndefine ok = string.upper(\"x\")\n"
    );
    assert_eq!(notes.len(), 3, "{notes:?}");
}

#[test]
fn audio_parts_and_formats() {
    let mut c = Converter::new(
        ["audio/ring.wav", "audio/theme.opus", "audio/old.aiff"].map(String::from).into_iter().collect(),
    );
    let out = c.convert(
        "t.rpy",
        "label start:\n    play sound \"<from 1 to 2.5>audio/ring.wav\"\n    play music theme\n    play sound \"audio/old.aiff\"\n    $ award(name=\"First\", points=2)\n    \"[quiz.end] and [bad thing?]\"\n",
    );
    assert!(out.contains("play sound \"audio/ring.wav\""), "{out}");
    assert!(out.contains("play music \"audio/theme.opus\""), "{out}");
    assert!(out.contains("# Ren'Py: $ award(name=\"First\", points=2)"), "{out}");
    assert!(out.contains("\"[quiz[\\\"end\\\"]] and [[bad thing?]\""), "{out}");
    has_note(&c, "partial playback `<from 1 to 2.5>` was dropped");
    has_note(&c, "`.aiff` audio does not play in Kulisa");
    assert!(!notes(&c).iter().any(|n| n.contains("`.opus`")), "Opus plays");
    has_note(&c, "`award(...)` calls Python code");
    has_note(&c, "`[bad thing?]` in the text");
}

#[test]
fn styles_are_one_note() {
    let mut c = Converter::default();
    c.convert("gui.rpy", "style a:\n    size 1\nstyle b is a\nstyle c:\n    size 2\n");
    assert_eq!(
        notes(&c),
        [
            "1: styles were left out: Kulisa templates style their screens in Luau (3 times; this is the first)"
        ]
    );
}

#[test]
fn keywords_match_the_story_language() {
    assert_eq!(KULISA_KEYWORDS, kulisa_story::ast::KEYWORDS);
}

#[test]
fn story_lines_that_need_left_out_names_are_left_out() {
    let story = "default plan = {}\n\nlabel start:\n    $ guess = {}\n    if plan.ok:\n        $ today = calendar.day\n    elif tutorial.ready:\n        \"No.\"\n    elif guess.ok:\n        \"Yes.\"\n";
    let mut stories = vec![("story/s.kulisa".to_string(), story.to_string())];
    let mut notes = Vec::new();
    drop_unresolved(&mut stories, &mut notes);
    assert_eq!(
        stories[0].1,
        "default plan = {}\n\nlabel start:\n    $ guess = {}\n    if plan.ok:\n        # Ren'Py: $ today = calendar.day\n        pass\n    # Ren'Py: elif tutorial.ready:\n    elif false:\n        \"No.\"\n    elif guess.ok:\n        \"Yes.\"\n"
    );
    assert_eq!(notes.len(), 2, "{notes:?}");
    let program = kulisa_story::compile(&[("s.kulisa", &stories[0].1)]);
    assert!(program.is_ok(), "{}", program.err().unwrap());
    // Ren'Py's own names (`_return`) are never converted.
    let mut c = Converter::default();
    let out = c.convert("t.rpy", "label start:\n    $ choice = _return\n");
    assert!(out.contains("# Ren'Py: $ choice = _return"), "{out}");
}

#[test]
fn reads_that_fail_on_nil() {
    assert_eq!(names_dereferenced("#bag + x.y ~= 2 and z[1] or f(1)"), ["bag", "x", "z", "f"]);
    assert_eq!(names_dereferenced("name .. \" and \" .. other"), Vec::<String>::new());
    assert_eq!(names_dereferenced("{ [WORK] = 1, [\"k\"] = v }"), ["WORK"]);
}

#[test]
fn layered_images_become_layer_folders() {
    let dir = std::env::temp_dir().join(format!("kulisa-renpy-layered-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let images = dir.join("game/images/kid");
    std::fs::create_dir_all(&images).unwrap();
    for f in ["kid_base", "kid_eyes_open", "kid_eyes_shut", "kid_mouth_smile", "kid_hat", "kid_glasses_round"]
    {
        std::fs::write(images.join(format!("{f}.png")), b"png").unwrap();
    }
    std::fs::write(dir.join("game/images/scarf.png"), b"png").unwrap();
    std::fs::create_dir_all(dir.join("game/gui")).unwrap();
    std::fs::write(dir.join("game/gui/main_menu.png"), b"png").unwrap();
    let script = r#"
define gui.main_menu_background = "gui/main_menu.png"
define moods = ["calm eyes_open smile", "cross eyes_shut wink", "unrelated eyes_blink"]

layeredimage kid:
    always "kid_base"
    group eyes auto prefix "eyes":
        attribute open default
    group mouth:
        attribute smile default "kid_mouth_smile"
        attribute frown "mouth/frown.png"
    group mood:
        attribute calm default null
        attribute cross null
    attribute hat
    if scarf_kind == "silk":
        "kid_glasses_round"
    else:
        "scarf"
    attribute_function Picker(moods)

label start:
    show kid cross
    "Hi."
    return

define scarf_kind = "wool"
image side kid = LayeredImageProxy("kid")
"#;
    std::fs::write(dir.join("game/script.rpy"), script).unwrap();
    let out = import(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let to: Vec<&str> = out.copies.iter().map(|(_, to)| to.as_str()).collect();
    for want in [
        "images/kid/base.png",
        "images/kid/01_eyes/eyes_open.png",
        "images/kid/01_eyes/default.png",
        "images/kid/01_eyes/eyes_shut.png",
        "images/kid/01_eyes/eyes_blink.png",
        "images/kid/02_mouth/smile.png",
        "images/kid/02_mouth/default.png",
        "images/kid/03_hat/hat.png",
        "images/kid/04_if/default.png",
    ] {
        assert!(to.contains(&want), "missing {want} in {to:#?}");
    }
    // The parts are in the layer folders only; images the layered image does not use stay.
    // The `if` layer takes the choice that holds for `scarf_kind`.
    let scarf = out.copies.iter().find(|(_, to)| to == "images/kid/04_if/default.png").unwrap();
    assert!(scarf.0.ends_with("scarf.png"), "{scarf:?}");
    assert_eq!(out.side_images, ["config.side_images.kid = true"]);
    assert!(!to.contains(&"images/kid_base.png"), "{to:#?}");
    assert!(to.contains(&"images/kid_glasses_round.png"), "{to:#?}");
    // The main menu's art comes along.
    assert!(to.contains(&"images/main menu.png"), "{to:#?}");
    assert_eq!(out.menu_background.as_deref(), Some("main menu"));
    let note = out.notes.iter().find(|n| n.message.starts_with("layeredimage `kid`")).unwrap();
    assert_eq!(note.line, 5);
    for part in [
        "a base, 4 layers and 5 looks",
        "blinking looks (`eyes_blink`) show their open-eyed image",
        "(calm, cross) can stand for other looks with `config.looks`",
        "layers without a default (hat) show nothing",
        "`attribute_function` (Python)",
        "images not found: `frown`",
    ] {
        assert!(note.message.contains(part), "`{part}` not in: {}", note.message);
    }
    assert!(!note.message.contains("`if` layers"), "the `if` was decided: {}", note.message);
    // The `attribute_function` list (a `null` attribute, then its looks) and the `null` default
    // become config.looks; looks without an image are named.
    assert_eq!(
        out.looks,
        ["config.looks.kid = { default = \"calm\", calm = \"eyes_open smile\", cross = \"eyes_shut wink\" }"]
    );
    assert!(
        note.message.contains("no image show nothing until images/kid/<layer>/<look>.png exists: `wink`"),
        "{}",
        note.message
    );
}

#[test]
fn renpy_input_becomes_an_input_prompt() {
    let mut c = converter();
    let src = r#"label start:
    $ name = renpy.input(_("Your name? {color=#f00}*{/color}"), default=_("Lydia"), length=20)
    $ answer = renpy.input("Why?")
    $ renpy.input("Anything else?")
    $ _x = renpy.input("No.")
    return
"#;
    let out = c.convert("script.rpy", src);
    for want in [
        "    $ name = \"Lydia\"\n    input name \"Your name? {color=#f00}*{/color}\"\n",
        "    $ answer = \"\"\n    input answer \"Why?\"\n",
        "    input \"Anything else?\"\n",
        "    # Ren'Py: $ _x = renpy.input(\"No.\")\n",
    ] {
        assert!(out.contains(want), "missing\n{want}\nin\n{out}");
    }
    has_note(&c, "`renpy.input` options `length=` were left out");
}

#[test]
fn flat_python_blocks_convert_line_by_line() {
    let mut c = converter();
    let src = "label start:\n    python:\n        name = renpy.input(\"Name?\")\n        name = name.strip() or \"Guy\"\n    python:\n        if x:\n            y = 1\n    return\n";
    let out = c.convert("script.rpy", src);
    assert!(
        out.contains("    $ name = \"\"\n    input name \"Name?\"\n    # Ren'Py: name = name.strip()"),
        "{out}"
    );
    // A block with statements inside stays whole, as a comment.
    assert!(out.contains("    # Ren'Py: python:\n    #    if x:"), "{out}");
}

#[test]
fn persistent_data_converts() {
    let script = "default persistent.quick_menus = True\ndefault persistent.reminder = None\ndefine persistent.odd = 1\n\nlabel start:\n    if not persistent.seen_ending:\n        \"First time here?\"\n    if persistent.reminder is None:\n        $ persistent.reminder = True\n    menu:\n        \"Rate it\" if not persistent.rated:\n            $ persistent.rated = True\n        \"Skip\" if not badge_garden in persistent.achievements:\n            pass\n    $ persistent.seen_ending = True\n    return\n";
    let mut c = Converter::default();
    c.prescan(script);
    let out = c.convert("t.rpy", script);
    for want in [
        "default persistent.quick_menus = true\n",
        "default persistent.reminder = nil\n",
        "    if not persistent.seen_ending:\n",
        "    if persistent.reminder == nil:\n        $ persistent.reminder = true\n",
        "        \"Rate it\" if not persistent.rated:\n            $ persistent.rated = true\n",
        "        \"Skip\" if not renpy_in(badge_garden, persistent.achievements):\n",
        "    $ persistent.seen_ending = true\n",
    ] {
        assert!(out.contains(want), "missing {want:?} in\n{out}");
    }
    assert!(!out.contains("persistent.odd"), "only defaults of persistent fields convert\n{out}");
    has_note(&c, "`define persistent.odd` was left out");
    // Nothing reads as left out: `persistent` is always there.
    let mut stories = vec![("story/t.kulisa".to_string(), out.clone())];
    let mut notes = Vec::new();
    drop_unresolved(&mut stories, &mut notes);
    assert_eq!(stories[0].1, out, "{notes:?}");
    let program = kulisa_story::compile(&[("t.kulisa", &out)]);
    assert!(program.is_ok(), "{}", program.err().unwrap());
}

#[test]
fn shows_take_looks_off() {
    let src = "label start:\n    show eileen -blush at left with dissolve\n    show eileen happy -hat\n    scene bg park -night\n    hide eileen -happy\n";
    let out = converter().convert("script.rpy", src);
    assert_eq!(
        out,
        "label start:\n    show eileen -blush at left with dissolve\n    show eileen happy -hat\n    scene bg park\n    hide eileen\n"
    );
    kulisa_story::compile(&[("t.kulisa", &out)]).unwrap();
}

#[test]
fn images_made_from_files_keep_their_first_file() {
    let mut c = converter();
    let src = "image goro_eyes_narrowblink = DynamicBlink(\"images/goro_narrow.png\", \"images/goro_shut.png\")\n\
               image wave = Animation(\"images/wave1.webp\", 0.5, \"images/wave2.webp\")\n\
               image sky = Solid(\"#000\")\n";
    c.convert("script.rpy", src);
    let names: Vec<(&str, &str)> = c.images.iter().map(|(n, p, ..)| (n.as_str(), p.as_str())).collect();
    assert_eq!(names, [("goro_eyes_narrowblink", "images/goro_narrow.png"), ("wave", "images/wave1.webp")]);
    assert!(c.notes.iter().any(|n| n.message.contains("`DynamicBlink(...)` became its first image")));
    assert_eq!(c.solids["sky"], "#000");
}

#[test]
fn the_look_of_the_screens_becomes_a_theme() {
    let dir = std::env::temp_dir().join(format!("kulisa-renpy-theme-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for f in [
        "gui/textbox.png",
        "gui/namebox.png",
        "gui/button/choice_idle_background.png",
        "gui/button/choice_hover_background.png",
        "fonts/Lato.ttf",
        "fonts/icons.ttf",
        "fonts/mono.ttf",
    ] {
        let p = dir.join("game").join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"x").unwrap();
    }
    let gui = r##"
define gui.accent_color = '#002ead'
define gui.text_font = "fonts/Lato.ttf"
define gui.interface_text_font = "fonts/mono.ttf"
define gui.text_size = 33
define gui.text_color = '#404040'
define gui.name_text_size = 40
define gui.textbox_height = 278
define gui.name_xpos = 450
define gui.name_ypos = 12
define gui.dialogue_xpos = 450
define gui.dialogue_ypos = 75
define gui.dialogue_width = 1116
define gui.namebox_borders = Borders(5, 5, 5, 5)
define gui.choice_button_width = 1185
define gui.choice_button_borders = Borders(150, 8, 150, 8)
define gui.choice_button_text_idle_color = '#404040'
define gui.choice_button_text_hover_color = "#ffffff"
define gui.choice_spacing = 33
define gui.quick_button_text_size = 25
define gui.quick_button_text_idle_color = "#666666"
"##;
    let screens = r##"
style default:
    properties gui.text_properties()
style window:
    xfill True
    ysize gui.textbox_height
    background Image("gui/textbox.png", xalign=0.5, yalign=1.0)
style namebox:
    xpos gui.name_xpos
    ypos gui.name_ypos
    background Frame("gui/namebox.png", gui.namebox_borders, tile=False)
    padding gui.namebox_borders.padding
style say_label:
    properties gui.text_properties("name", accent=True)
style say_dialogue:
    properties gui.text_properties("dialogue")
    xpos gui.dialogue_xpos
    xsize gui.dialogue_width
    ypos gui.dialogue_ypos
style choice_vbox:
    xalign 0.5
    ypos 405
    yanchor 0.5
    spacing gui.choice_spacing
style choice_button is default:
    properties gui.button_properties("choice_button")
style choice_button_text is default:
    properties gui.button_text_properties("choice_button")
style quick_button_text:
    properties gui.button_text_properties("quick_button")

screen quick_menu():
    hbox:
        xalign 0.55
        yalign 0.98
        textbutton _("{icon=icon-back} Back") action Rollback()
        textbutton _("Save") action ShowMenu('save')
        textbutton _("Dance") action Function(dance)

screen ctc(arg=None):
    hbox:
        xalign 0.96
        yalign 0.96
        spacing 10
        text "{icon=icon-down}" at bob:
            size 40
            color gui.accent_color
        text _("Click to continue"):
            font gui.interface_text_font
            size 24
            color gui.accent_color

label start:
    "Hi."
    return
"##;
    let icons = r##"
init python:
    font_ui_ico = 'fonts/icons.ttf'
    icons = {
        'icon-back': u'\ue900',
        'icon-down': u'\ue92c',
    }
    def icon_tag(tag, argument):
        return [(renpy.TEXT_TAG, "font=" + font_ui_ico), (renpy.TEXT_TEXT, icons[argument]), (renpy.TEXT_TAG, "/font")]
    config.self_closing_custom_text_tags["icon"] = icon_tag
"##;
    std::fs::write(dir.join("game/gui.rpy"), gui).unwrap();
    std::fs::write(dir.join("game/screens.rpy"), screens).unwrap();
    std::fs::write(dir.join("game/icons.rpy"), icons).unwrap();
    let out = import(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let line = |part: &str| {
        out.theme.iter().find(|l| l.starts_with(&format!("theme.{part} ="))).cloned().unwrap_or_default()
    };
    assert_eq!(line("textbox"), "theme.textbox = { image = \"gui/renpy/textbox.png\", height = 278 }");
    assert_eq!(
        line("name"),
        "theme.name = { x = 450, y = 12, font = \"fonts/Lato.ttf\", size = 40, color = \"#002ead\", box = { image = \"gui/renpy/namebox.png\", slice = { 5, 5, 5, 5 }, padding = { 5, 5, 5, 5 } } }"
    );
    assert!(
        line("dialogue").contains(
            "x = 450, y = 75, width = 1116, font = \"fonts/Lato.ttf\", size = 33, color = \"#404040\""
        ),
        "{}",
        line("dialogue")
    );
    let choice = line("choice");
    for part in [
        "y = 405",
        "spacing = 33",
        "width = 1185",
        "slice = { 150, 8, 150, 8 }",
        "hover_color = \"#ffffff\"",
        "hover = \"gui/renpy/button/choice_hover_background.png\"",
    ] {
        assert!(choice.contains(part), "`{part}` not in {choice}");
    }
    let quick = line("quick");
    assert!(
        quick.contains("items = { { label = \"Back\", action = \"back\", icon = \"\\u{e900}\" }, { label = \"Save\", action = \"save\" } }"),
        "{quick}"
    );
    assert!(
        quick.contains("x = 0.55, y = 0.98") && quick.contains("icon_font = \"fonts/icons.ttf\""),
        "{quick}"
    );
    let ctc = line("ctc");
    assert!(ctc.contains("text = \"Click to continue\", font = \"fonts/mono.ttf\", size = 24, color = \"#002ead\", icon = \"\\u{e92c}\""), "{ctc}");
    let to: Vec<&str> = out.copies.iter().map(|(_, to)| to.as_str()).collect();
    for want in [
        "gui/renpy/textbox.png",
        "gui/renpy/button/choice_idle_background.png",
        "fonts/Lato.ttf",
        "fonts/icons.ttf",
        "fonts/mono.ttf",
    ] {
        assert!(to.contains(&want), "missing {want} in {to:#?}");
    }
    assert!(
        out.notes
            .iter()
            .any(|n| n.message.contains("`Dance`: its action `Function(dance)` is not converted"))
    );
}

#[test]
fn composites_show_their_first_part() {
    let dir = std::env::temp_dir().join(format!("kulisa-renpy-composite-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("game/images/rooms")).unwrap();
    for f in ["images/rooms/bg room_empty.png", "images/hall.png", "images/plant.png"] {
        std::fs::write(dir.join("game").join(f), b"png").unwrap();
    }
    let script = r#"
image bg room = LiveComposite(
    (1920, 1080),
    (0, 0), 'bg room_empty',
    (0, 0), ConditionSwitch("has_plant", "plant", True, Null()),
    )
image bg hall = Composite((1920, 1080), (0, 0), "images/hall.png", (10, 20), "plant")
image bg odd = Composite((1920, 1080), (5, 0), "plant")

label start:
    scene bg room
    "Hi."
    return
"#;
    std::fs::write(dir.join("game/script.rpy"), script).unwrap();
    let out = import(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let room = out.copies.iter().find(|(_, to)| to == "images/bg room.png").expect("bg room");
    assert!(room.0.ends_with("bg room_empty.png"), "{room:?}");
    let hall = out.copies.iter().find(|(_, to)| to == "images/bg hall.png").expect("bg hall");
    assert!(hall.0.ends_with("hall.png"), "{hall:?}");
    assert!(!out.copies.iter().any(|(_, to)| to.starts_with("images/bg odd")));
    let notes: Vec<&str> = out.notes.iter().map(|n| n.message.as_str()).collect();
    assert!(
        notes.iter().any(|n| n.contains("`bg room` = `LiveComposite(...)` shows only its first part `bg room_empty`")),
        "{notes:#?}"
    );
    assert!(notes.iter().any(|n| n.contains("image `bg odd` is not a plain file")), "{notes:#?}");
}

#[test]
fn layer_dicts_local_labels_and_run_on_labels() {
    let src = r##"define narrator_nvl = Character(kind=nvl, what_color="#666666")
default persistent.fx = { 'master' : dissolve } # can be turned off
define creditss = """Line one
Line two"""

label chapter:
    label .start:
        "One."
        with persistent.fx
        if flag:
            label .inner:
                "Inside."
        jump .start
    jump chapter.start

label run_on:

label .scene:
narrator_nvl "Top level, after an empty label."
jump .inner
"##;
    let mut c = Converter::new(Default::default());
    c.prescan(src);
    let out = c.convert("script.rpy", src);
    for want in [
        "define narrator_nvl = Character(\"\", { what_color = \"#666666\" })",
        "label chapter_start:",
        "    with fx",
        "    jump chapter_start",
        "label run_on:",
        "label run_on_scene:",
        "    narrator_nvl \"Top level, after an empty label.\"",
    ] {
        assert!(out.contains(want), "`{want}` not in:\n{out}");
    }
    assert!(!out.contains("\nLine two"), "{out}");
    assert_eq!(c.transitions["fx"], "config.transitions.dissolve");
    let mut stories = vec![("story/script.kulisa".to_string(), out)];
    let mut notes = Vec::new();
    super::drop_dead_jumps(&mut stories, &mut notes);
    // `.inner` sits inside an `if`, so it was flattened and the jump to it is left out.
    assert!(stories[0].1.contains("# Ren'Py: jump run_on_inner"), "{}", stories[0].1);
    assert!(notes.iter().any(|n| n.message.contains("no label `run_on_inner`")));
}

const MOVEMENT: &str = r##"
define config.screen_width = 1280
define config.screen_height = 720
define charamove = MoveTransition(1.0)
define persistent.fast = { 'master' : Dissolve(0.2) }
define eyes = ImageDissolve("eyes.png", 2.0, 64)

transform closeleft:
    xpos 0.25 xanchor 0.5 yalign 1.0

transform hop(height=20):
    yoffset -height
    linear 0.25 yoffset 0
    pause 1.0
    repeat

transform spare:
    alpha 0.5

image logo turning:
    "logo.png"
    rotate 0
    linear 2.0 rotate 360
    repeat

label start:
    scene sky with eyes
    show logo turning at truecenter
    show mila happy at closeleft
    with charamove
    "Hello." with persistent.fast
    show mila sad at closeleft:
        alpha 0.0
        parallel:
            ease 0.5 alpha 1.0
        parallel:
            linear 1.0 xpos 640
    show mila at hop
    show mila:
        xalign 0.5
        block:
            linear 0.5 xalign 1.0
            linear 0.5 xalign 0.0
            repeat
    show mila happy as twin at right behind mila
    with Pause(0.5)
    show twin:
        crop (0, 0, 100, 100)
        xpos 0.75
    show logo still
    show logo turning at right
    "It turns."
    show logo turning:
        linear 1.0 xalign 0.0
    show logo turning:
        linear 1.0 xalign 1.0
    show logo still with dissolve
    hide mila with spin
    with None
    "He comes in from the side."
    show logo still at offscreenright
    with None
    stop music
    show logo at right
    with move
    return
"##;

#[test]
fn movement_converts() {
    let mut c = Converter::default();
    c.prescan(MOVEMENT);
    let out = c.convert("t.rpy", MOVEMENT);
    let expected = r##"label start:
    scene sky with eyes
    show logo turning at truecenter:
        rotation 0
        rotation 360 over 2
        repeat
    show mila happy at closeleft
    with charamove
    with fast
    "Hello."
    show mila sad at closeleft:
        opacity 0
        opacity 1 over 0.5 in_out_sine, pos_x 0.5 over 1
    show mila at hop
    show mila:
        align_x 0.5
    show mila:
        align_x 1 over 0.5
        align_x 0 over 0.5
        repeat
    show twin mila happy at right
    pause 0.5
    show twin:
        pos_x 0.75
    # Ren'Py: crop (0, 0, 100, 100)
    show logo still:
        rotation 0
    show logo turning at right:
        rotation 0
        rotation 360 over 2
        repeat
    "It turns."
    show logo turning:
        rotation 0
        align_x 0 over 1
    animate logo logo_turning_loop
    show logo turning:
        align_x 1 over 1
    show logo still
    animate logo
    with dissolve
    hide mila with spin
    "He comes in from the side."
    show logo still at offscreenright
    stop music
    with none
    show logo at right
    with move
    return
"##;
    assert_eq!(out, expected);
    let movement = c.movement_file().unwrap();
    let transforms = r##"# Places and movements of the Ren'Py game, for `show x at NAME` and steps.

transform closeleft:
    pos_x 0.25 anchor_x 0.5 align_y 1

transform hop:
    y -20
    y 0 over 0.25
    pause 1
    repeat

transform logo_turning_loop:
    rotation 0
    rotation 360 over 2
    repeat
"##;
    assert_eq!(movement, transforms);
    let program = kulisa_story::compile(&[("t.kulisa", &out), ("movement.kulisa", &movement)]);
    assert!(program.is_ok(), "{}", program.err().unwrap());

    assert_eq!(
        notes(&c),
        [
            "45: `behind mila` was dropped",
            "47: `crop` has no counterpart in steps, so it was left out",
            "51: something turns around the point it stands on; in Ren'Py it is around its middle (2 times; this is the first)",
            "58: the transition `spin` plays as a dissolve: it is made in Python",
            "17: transforms that no picture of the story uses were left out: `spare`",
        ]
    );
    let config = c.config();
    let settings = |table: &str| &config.iter().find(|(t, _)| *t == table).unwrap().1;
    assert_eq!(settings("background_scale").lines().last(), Some("config.background_scale = 1"));
    assert!(settings("background_positions").contains("truecenter = { align_x = 0.5, align_y = 0.5 },"));
    assert_eq!(
        settings("transitions").lines().skip(1).collect::<Vec<_>>(),
        [
            "for name, transition in {",
            "    charamove = { move = true, time = 1 },",
            "    eyes = { shader = \"shaders/wipe.wgsl\", time = 2, params = { 6, 0.25 }, mask = \"masks/eyes.png\" },",
            "    fast = { shader = \"shaders/dissolve.wgsl\", time = 0.2 },",
            "    spin = config.transitions.dissolve,",
            "} do",
            "    config.transitions[name] = transition",
            "end",
        ]
    );
}

/// Found by importing random scripts.
#[test]
fn odd_animations_compile() {
    let steps = |block: &str| {
        let script = format!(
            "transform still:\n    xpos -1\ntransform spin:\n    linear 1.0 rotate 360\n    spin\n\
             transform ping:\n    pong\n    pong\ntransform pong:\n    ping\n    repeat 5\n\
             transform wait:\n    repeat 5\ntransform sudden:\n    linear 2.0 alpha 0.5\n    time 0\n\
             transform twice:\n    ypos 0\n    repeat 2\n\
             label start:\n    show mila{block}\n    \"Hi.\"\n"
        );
        let mut c = Converter::default();
        c.prescan(&script);
        let story = c.convert("t.rpy", &script);
        let movement = c.movement_file();
        let mut files = vec![("t.kulisa", story.as_str())];
        files.extend(movement.as_deref().map(|m| ("movement.kulisa", m)));
        if let Err(e) = kulisa_story::compile(&files) {
            panic!("{block}\n{story}\n{}\n{e}", movement.unwrap_or_default());
        }
        let steps = story.lines().skip(2).take_while(|l| l.starts_with("        "));
        (steps.map(|l| l.trim().to_string()).collect::<Vec<_>>().join("; "), c.notes)
    };
    // Transforms that play themselves, or each other.
    let (spin, notes) = steps(":\n        spin\n        alpha 0.5");
    assert_eq!(spin, "rotation 360 over 1; opacity 0.5");
    assert!(notes.iter().any(|n| n.message.contains("`spin` plays itself")), "{notes:?}");
    for at in ["spin", "ping", "wait", "sudden", "still, wait", "twice"] {
        steps(&format!(" at {at}"));
        steps(&format!(" at {at}:\n        linear 0.5 xpos 0.3"));
        steps(&format!(":\n        linear 0.5 {at}\n        repeat"));
    }
    // What stands below a `repeat` never plays.
    let (loops, _) = steps(
        ":\n        linear 0.5 xpos 0.3\n        repeat 3\n        linear 0.5 xpos 0.4\n        repeat",
    );
    assert_eq!(loops, "pos_x 0.3 over 0.5; repeat 3");
    let (endless, _) = steps(
        ":\n        block:\n            linear 0.5 xpos 0.3\n            repeat\n        time 40\n        xpos 0.4",
    );
    assert_eq!(endless, "pos_x 0.3 over 0.5; repeat");
    // Constants made of each other, as when a later file changes one.
    let mut c = Converter::default();
    c.prescan("define near = far\ndefine far = near * 2\n");
    c.convert("t.rpy", "label start:\n    show mila:\n        xpos far\n    with Dissolve(near)\n");
    assert!(c.notes.iter().any(|n| n.message.contains("cannot tell a value of `xpos`")), "{:?}", c.notes);
    // Loops in loops end somewhere.
    let nested = "        block:\n            linear 0.1 xpos 0.3\n            linear 0.1 xpos 0.4\n            repeat 90000\n";
    let (long, notes) = steps(&format!(":\n{nested}        ypos 0.5"));
    assert!((100..1000).contains(&long.split("; ").count()), "{}", long.len());
    assert!(notes.iter().any(|n| n.message.contains("too long to write out")), "{notes:?}");
    // A loop that only waits, and one after something that another movement takes over.
    let waits = "xpos 0.3\n            block:\n                time 0.3\n                repeat";
    let after = "linear 0.5 alpha 0.5\n            block:\n                linear 0.5 xoffset 10\n                repeat";
    for (block, expected) in [(waits, "pos_x 0.3 opacity 1"), (after, "opacity 1; pause 0.5; x 10 over 0.5")]
    {
        let (both, _) = steps(&format!(
            ":\n        parallel:\n            {block}\n        parallel:\n            alpha 1.0"
        ));
        assert_eq!(both, expected);
    }
}

#[test]
fn pictures_of_several_images_and_colors_go_to_the_settings() {
    let dir = std::env::temp_dir().join(format!("kulisa-renpy-pictures-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("game/images")).unwrap();
    std::fs::create_dir_all(dir.join("game/fx")).unwrap();
    for f in ["images/fire low.png", "fx/high.png", "fx/eyes.png"] {
        std::fs::write(dir.join("game").join(f), b"png").unwrap();
    }
    let script = r##"
image sky = Solid("#204060")
image evening = "sky"
image bg night = "black"
image fire:
    "fire low" with Dissolve(0.2)
    pause 1
    "fx/high.png" with Dissolve(0.2)
    pause 1
    "fire low"
    pause 0.5
    "fx/high.png"
    pause 0.5
    repeat
image flame = "fire"
image half:
    "fire low"
    pause 1
    "gone.png"
    pause 1
    repeat
image faint:
    "#0000"
    "#000" with Dissolve(3)
define eyes = ImageDissolve("fx/eyes.png", 2.0)
define lids = ImageDissolve("fx/lids.png", 2.0)

label start:
    scene evening with eyes
    show flame with lids
    return
"##;
    std::fs::write(dir.join("game/script.rpy"), script).unwrap();
    let out = import(&dir).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let settings = |table: &str| -> Vec<&str> {
        out.config.iter().filter(|(t, _)| *t == table).flat_map(|(_, lines)| lines.lines()).collect()
    };
    assert_eq!(
        settings("solids"),
        [
            "config.solids[\"bg night\"] = \"#000\"",
            "config.solids.evening = \"#204060\"",
            "config.solids.faint = \"#000\"",
            "config.solids.sky = \"#204060\"",
        ]
    );
    let fire = [
        "    { \"fire low\", 1, fade = 0.2 },",
        "    { \"fire 2\", 1, fade = 0.2 },",
        "    { \"fire low\", 0.5 },",
        "    { \"fire 2\", 0.5 },",
        "}",
    ];
    let mut frames = vec!["config.frames.fire = {"];
    frames.extend(fire);
    frames.push("config.frames.flame = {");
    frames.extend(fire);
    frames.extend(["config.frames.half = {", "    { \"fire low\", 1 },", "}"]);
    assert_eq!(settings("frames"), frames);
    let copies: Vec<&str> = out.copies.iter().map(|(_, to)| to.as_str()).collect();
    assert_eq!(copies, ["images/fire low.png", "images/fire 2.png", "masks/eyes.png"]);
    assert!(settings("transitions").contains(&"    lids = config.transitions.dissolve,"));
    let said: Vec<&str> = out.notes.iter().map(|n| n.message.as_str()).collect();
    assert_eq!(
        said,
        [
            "image `half 2`: `gone.png` was not found",
            "image `faint` shows only its last picture, as colors cannot play among images",
            "the image `fx/lids.png` of a transition was not found; it plays as a dissolve",
        ]
    );
}
