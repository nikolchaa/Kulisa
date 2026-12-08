//! The game's own main menu: which menus convert, what the Luau says and what is noted.
//! (`kulisa-lua`'s `renpy_menu` test runs a converted menu in the template.)

use std::path::PathBuf;

use kulisa_renpy::Import;

const GUI: &str = r##"
init python:
    gui.init(1280, 720)

define gui.accent_color = '#336699'
define gui.hover_color = gui.accent_color
define gui.idle_color = u'#777'
define gui.interface_text_size = 24
define gui.button_text_size = gui.interface_text_size
define gui.button_text_idle_color = gui.idle_color
define gui.button_text_hover_color = gui.hover_color
define gui.button_borders = Borders(4, 5, 6, 7)
define gui.navigation_xpos = 40
define gui.navigation_spacing = 8
define gui.show_name = True
define gui.main_menu_background = "gui/main_menu.png"

style default:
    properties gui.text_properties()
style button:
    properties gui.button_properties("button")
style button_text:
    properties gui.text_properties("button")
    yalign 0.5
style gui_text:
    properties gui.text_properties("interface")
"##;

/// A project with one script, `GUI`, the given screens and a few files.
fn import(name: &str, screens: &str) -> Import {
    let dir = std::env::temp_dir().join(format!("kulisa-renpy-menu-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let files: &[(&str, &str)] = &[
        ("game/script.rpy", "label start:\n    \"Hello.\"\n    return\n"),
        ("game/gui.rpy", GUI),
        ("game/screens.rpy", screens),
        ("game/gui/main_menu.png", "png"),
        ("game/gui/button/idle_background.png", "png"),
        ("game/art/paper.png", "png"),
        ("game/art/tape.png", "png"),
        ("game/art/go_idle.png", "png"),
        ("game/art/go_hover.png", "png"),
        ("game/images/lantern.png", "png"),
        ("game/fonts/hand.ttf", "ttf"),
    ];
    for (path, text) in files {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    let mut imported = kulisa_renpy::import(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    // Until the menu is written, its screens count as left out.
    if imported.main_menu.is_some() {
        assert!(noted(&imported, "screen `main_menu` was left out"), "{:?}", imported.notes);
        assert!(!noted(&imported, "main menu:"), "{:?}", imported.notes);
    }
    imported.use_main_menu();
    imported
}

fn luau(imported: &Import) -> &str {
    &imported.main_menu.as_ref().expect("a converted menu").luau
}

fn copied(imported: &Import) -> Vec<&str> {
    let mut to: Vec<&str> =
        imported.main_menu.as_ref().unwrap().copies.iter().map(|(_, d): &(PathBuf, _)| d.as_str()).collect();
    to.sort();
    to
}

fn noted(imported: &Import, what: &str) -> bool {
    imported.notes.iter().any(|n| n.message.contains(what))
}

#[track_caller]
fn has(text: &str, what: &str) {
    assert!(text.contains(what), "`{what}` is missing from:\n{text}");
}

/// A row of buttons with their own backgrounds, as a game that left Ren'Py's layout has.
const ROW: &str = r##"
screen shelf():
    hbox:
        style_prefix "shelf"
        xalign 0.5
        yalign 0.9
        spacing 10

        textbutton _("Begin") action Start():
            background "art/tape.png"

        textbutton _("Pick up") action ShowMenu("load"):
            text_idle_color '#fff'

        null width 50

        textbutton "Options" action ShowMenu("preferences")
        textbutton "Credits" action ShowMenu("about")
        textbutton "Website" action OpenURL("https://example.org")

        if renpy.variant("pc"):
            textbutton "Leave" action Quit(confirm=not main_menu)

        if persistent.finished:
            textbutton "Secret" action Start("secret")

style shelf_button is gui_button
style shelf_button_text is gui_button_text
style shelf_button:
    size_group "shelf"
    background "art/paper.png"
    padding (1, 2, 3, 4)
    xsize 200
    ysize 100
style shelf_button_text:
    font "fonts/hand.ttf"
    idle_color '#123456'
    text_align 0.5
    xalign 0.5

screen main_menu():
    tag menu
    add gui.main_menu_background
    use shelf
"##;

#[test]
fn converts_a_row_of_styled_buttons() {
    let imported = import("row", ROW);
    let menu = luau(&imported);
    // The box, where Ren'Py puts it.
    has(menu, "ui.row({\n            anchor = { 0.5, 0.9 },\n            gap = 10,");
    // The style's look, then what a button says for itself.
    has(menu, "width = 200,\n                height = 100,");
    has(menu, "padding = { 2, 3, 4, 1 },");
    has(menu, "background = \"menu/art/tape.png\",");
    has(menu, "background = \"menu/art/paper.png\",");
    has(menu, "local font1 = kulisa.load_font(\"menu/fonts/hand.ttf\")[1]");
    has(
        menu,
        "ui.text({ text = t(\"Begin\"), font = font1, size = 24, color = \"#123456\", \
         hover_color = \"#336699\", align = \"center\", anchor = { 0.5, 0.5 } })",
    );
    has(menu, "text = t(\"Pick up\"), font = font1, size = 24, color = \"#fff\"");
    has(menu, "ui.box({\n                width = 50,\n            }),");
    // The template's actions.
    has(
        menu,
        "id = \"start\",\n                autofocus = true,\n                on_click = actions.start,",
    );
    has(menu, "on_click = open(\"load\"),");
    has(menu, "on_click = open(\"prefs\"),");
    has(menu, "kulisa.window.can_quit and ui.button({\n                on_click = actions.quit,");
    // The background is the stage's.
    assert!(!menu.contains("main_menu.png"), "{menu}");
    assert_eq!(
        copied(&imported),
        ["menu/art/paper.png", "menu/art/tape.png", "menu/fonts/hand.ttf"],
        "only what the menu uses"
    );
    // What was changed or left out is said, and the screens are not reported as left out.
    assert!(noted(&imported, "no `about` menu: button `Credits` opens `prefs` instead"));
    assert!(noted(&imported, "button `Website` was left out: `OpenURL"));
    assert!(!menu.contains("Website"), "{menu}");
    assert!(noted(&imported, "the condition `persistent.finished` was taken as false"));
    assert!(!menu.contains("Secret"), "{menu}");
    assert!(noted(&imported, "`screen main_menu` (with `shelf`) was converted"));
    assert!(!noted(&imported, "screen `main_menu` was left out"));
    assert!(!noted(&imported, "screen `shelf` was left out"));
}

/// What Ren'Py generates for a new project, trimmed.
const STOCK: &str = r##"
screen navigation():
    vbox:
        style_prefix "navigation"
        xpos gui.navigation_xpos
        yalign 0.5
        spacing gui.navigation_spacing

        if main_menu:
            textbutton _("Start") action Start()
        else:
            textbutton _("Save") action ShowMenu("save")

        textbutton _("Load") action ShowMenu("load")
        textbutton _("About") action ShowMenu("about")

        if renpy.variant("pc") or (renpy.variant("web") and not renpy.variant("mobile")):
            textbutton _("Help") action ShowMenu("help")

        if renpy.variant("pc"):
            textbutton _("Quit") action Quit(confirm=not main_menu)

style navigation_button is gui_button
style navigation_button_text is gui_button_text
style navigation_button:
    size_group "navigation"
    properties gui.button_properties("navigation_button")
style navigation_button_text:
    properties gui.button_text_properties("navigation_button")

screen main_menu():
    tag menu
    style_prefix "main_menu"
    add gui.main_menu_background
    frame:
        pass
    use navigation
    if gui.show_name:
        vbox:
            text "[config.name!t]":
                style "main_menu_title"
            text "[config.version]":
                style "main_menu_version"

style main_menu_frame is empty
style main_menu_frame:
    xsize 280
    yfill True
    background "art/paper.png"
"##;

#[test]
fn leaves_the_stock_layout_to_the_template() {
    let imported = import("stock", STOCK);
    assert!(imported.main_menu.is_none(), "{}", imported.main_menu.unwrap().luau);
    assert!(!noted(&imported, "main menu"), "{:?}", imported.notes);
    assert!(noted(&imported, "screen `main_menu` was left out"));
    assert!(noted(&imported, "screen `navigation` was left out"));
}

#[test]
fn a_moved_or_restyled_stock_menu_converts() {
    let moved = STOCK.replace("xpos gui.navigation_xpos", "xalign 1.0");
    let imported = import("moved", &moved);
    let menu = luau(&imported);
    has(
        menu,
        "ui.column({\n            anchor = { 1, 0.5 },\n            gap = 8,\n            align = \"stretch\",",
    );
    // Ren'Py's own button background, as a frame with the gui's borders.
    has(
        menu,
        "background = \"menu/gui/button/idle_background.png\",\n                slice = { 4, 5, 6, 7 },",
    );
    // The darkening frame, the title and the version come along.
    has(
        menu,
        "width = 280,\n            height = \"100%\",\n            background = \"menu/art/paper.png\",",
    );
    has(menu, "ui.text({ text = t(config.title), ");
    has(menu, "ui.text({ text = config.version, ");
    has(menu, "kulisa.screen.profile == \"desktop\" and ui.button({");

    let restyled = STOCK.replace(
        "    properties gui.button_text_properties(\"navigation_button\")",
        "    properties gui.button_text_properties(\"navigation_button\")\n    idle_color '#abcdef'",
    );
    has(luau(&import("restyled", &restyled)), "color = \"#abcdef\"");
}

#[test]
fn places_widgets_as_renpy_does() {
    let imported = import(
        "places",
        r##"
screen main_menu():
    add "lantern" xpos 100 ypos 50
    add "art/paper.png" align (1.0, 0.0)
    add "art/tape.png" pos (0.5, 0.5) anchor (0.0, 1.0) xoffset -3
    imagebutton:
        auto "art/go_%s.png"
        xcenter 640
        ypos 600
        action [Hide("main_menu"), Start()]
    frame:
        background Solid("#0008")
        xpos 20
        ypos 30
        padding (5, 6)
        has vbox spacing 3
        textbutton "Load" action ShowMenu("load") text_size 40
        text "Hi {b}there{/b} v[config.version]" at wobble
    viewport:
        textbutton "Hidden" action Start()
"##,
    );
    let menu = luau(&imported);
    has(
        menu,
        "ui.image({\n            image = \"menu/images/lantern.png\",\n            x = 100,\n            y = 50,",
    );
    has(menu, "image = \"menu/art/paper.png\",\n            anchor = { 1, 0 },\n        }),");
    // pos - anchor * size, as an offset from where Kulisa's anchor puts it.
    has(menu, "anchor = { 0, 1 },\n            x = 637,\n            y = -360,");
    // 640 - half the button: the anchor's half of the screen is taken off.
    has(menu, "on_click = actions.start,\n            anchor = { 0.5, 0 },\n            y = 600,");
    has(menu, "ui.image({ image = \"menu/art/go_idle.png\", hover_image = \"menu/art/go_hover.png\" }),");
    has(menu, "x = 20,\n            y = 30,\n            padding = { 6, 5, 6, 5 },");
    has(menu, "background = \"#00000088\",");
    has(menu, "ui.column({\n                gap = 3,");
    has(menu, "text = t(\"Load\"), font = config.font, size = 40");
    has(menu, "t(\"Hi {b}there{/b} v{version}\", { version = config.version })");
    assert!(noted(&imported, "`viewport` was not converted"));
    assert!(noted(&imported, "animations (`at`) were dropped"));
    assert!(noted(&imported, "only one action of"));
}

#[test]
fn keeps_the_template_menu_without_a_way_to_start() {
    let imported = import(
        "stuck",
        "screen main_menu():\n    imagemap:\n        ground \"art/paper.png\"\n        hotspot (0, 0, 10, 10) action Start()\n",
    );
    assert!(imported.main_menu.is_none());
    assert!(noted(&imported, "`imagemap` was not converted"));
    assert!(noted(&imported, "the template's menu is used"));
}

#[test]
fn other_devices_styles_and_screens_are_not_read() {
    let screens = format!(
        "{ROW}\nstyle shelf_button:\n    variant \"small\"\n    xsize 900\n\n\
         screen main_menu():\n    variant \"touch\"\n    textbutton \"Tap\" action Start()\n"
    );
    let menu_of = import("variants", &screens);
    let menu = luau(&menu_of);
    has(menu, "width = 200,");
    assert!(!menu.contains("Tap") && !menu.contains("900"), "{menu}");
}

#[test]
fn reads_the_older_style_group_and_has() {
    let imported = import(
        "older",
        "screen main_menu():\n    tag menu\n    frame:\n        style_group \"mm\"\n        xalign .98\n        \
         yalign .98\n\n        has vbox\n\n        textbutton _(\"Start Game\") action Start()\n\n\
         style mm_button:\n    xsize 222\n",
    );
    let menu = luau(&imported);
    has(menu, "anchor = { 0.98, 0.98 },");
    has(menu, "width = 222,");
}
