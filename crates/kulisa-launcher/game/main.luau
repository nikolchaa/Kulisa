-- The Kulisa launcher: a list of games and buttons for what `kulisa` does to them. A Kulisa
-- game like any other, using only the public API, plus the `launcher` table that the
-- kulisa-launcher program adds (src/host.rs): it runs `kulisa`, lists folders and opens things.

local ui = kulisa.ui

kulisa.save.setup({ version = 1 })
kulisa.load_font("fonts/Inter-Regular.ttf")
kulisa.load_font("fonts/Inter-Bold.ttf")
local FONT = "Inter"

local C = {
    bg = "#121218",
    panel = "#1a1a22",
    raised = "#262630",
    hover = "#32323e",
    selected = "#2c2c38",
    line = "#2a2a34",
    text = "#ece9e2",
    faint = "#8f8c99",
    accent = "#ff6a3d",
    accent_hover = "#ff8459",
    ok = "#7fd18b",
    bad = "#ff7b72",
    command = "#9db8ff",
}
kulisa.screen.clear = C.bg

local TARGETS = { "windows", "linux", "macos", "web", "android" }
if kulisa.platform == "macos" then
    table.insert(TARGETS, "ios")
end
local TARGET_NAMES = {
    windows = "Windows",
    linux = "Linux",
    macos = "macOS",
    web = "Web",
    android = "Android",
    ios = "iOS",
}

-- Settings kept between sessions ----------------------------------------------------------

local settings = { projects = launcher.home, editor = "code" }
local saved = kulisa.persist.read("settings")
if type(saved) == "table" then
    for k, v in saved do
        settings[k] = v
    end
end

local function save_settings()
    kulisa.persist.write("settings", settings)
end

-- Text helpers ----------------------------------------------------------------------------

-- Text shown as it is: `{` starts markup in Kulisa text.
local function plain(s: string): string
    return (string.gsub(s, "{", "{{"))
end

local function label(text: string, o)
    o = o or {}
    o.text = text
    o.font = o.font or FONT
    o.size = o.size or 15
    o.color = o.color or C.text
    return ui.text(o)
end

local function bold(text: string, o)
    return label("{b}" .. text .. "{/b}", o)
end

local function rounded(color: string)
    return { image = "gui/round.png", tint = color }
end

local function button(text: string, on_click, o)
    o = o or {}
    local primary = o.primary
    return ui.button({
        key = o.key or text,
        id = o.id or o.key or text,
        padding = { 9, 16 },
        background = "gui/round.png",
        slice = 8,
        tint = primary and C.accent or C.raised,
        hover_tint = primary and C.accent_hover or C.hover,
        disabled = o.disabled,
        disabled_opacity = 0.4,
        cursor = "pointer",
        on_click = on_click,
        label(text, { size = o.size or 15, color = primary and "#ffffff" or C.text }),
    })
end

local function input(id: string, value, placeholder: string, o)
    o = o or {}
    return ui.input({
        id = id,
        value = value,
        placeholder = placeholder,
        width = o.width or "fill",
        padding = { 9, 12 },
        size = 15,
        font = FONT,
        color = C.text,
        placeholder_color = C.faint,
        background = "gui/round.png",
        slice = 8,
        tint = C.raised,
        hover_tint = C.hover,
        on_submit = o.on_submit,
    })
end

-- Projects --------------------------------------------------------------------------------

local projects = ui.signal({})
local selected = ui.signal(nil)

local function fingerprint(list): string
    local parts = {}
    for _, p in list do
        table.insert(parts, p.dir .. "|" .. (p.title or "") .. "|" .. (p.version or "") .. "|" .. (p.error or ""))
    end
    return table.concat(parts, "\n")
end
local last_fingerprint = nil

local function refresh()
    local list = launcher.projects(settings.projects)
    local print = fingerprint(list)
    if print ~= last_fingerprint then
        last_fingerprint = print
        projects:set(list)
    end
    local sel = selected:peek()
    local found = false
    for _, p in list do
        found = found or p.dir == sel
    end
    if not found then
        selected:set(list[1] and list[1].dir)
    end
end

-- Running kulisa --------------------------------------------------------------------------

local MAX_LINES = 400
local lines = {}
local log = ui.signal("")
local job = ui.signal(nil)
local status = ui.signal("Ready.")

local function add(text: string, kind: string?)
    local color = kind == "command" and C.command
        or kind == "ok" and C.ok
        or kind == "bad" and C.bad
        or (string.find(text, "^error") or string.find(text, ": error:")) and C.bad
        or nil
    local line = plain(text)
    if color then
        line = "{color=" .. color .. "}" .. line .. "{/color}"
    end
    table.insert(lines, line)
    while #lines > MAX_LINES do
        table.remove(lines, 1)
    end
end

local function flush_log()
    log:set(table.concat(lines, "\n"))
end

local function quoted(arg: string): string
    return if string.find(arg, " ") then '"' .. arg .. '"' else arg
end

-- Runs `kulisa ARGS`, showing its output. `o.on_line(line)` sees each line, `o.on_done(ok)`
-- runs at the end. One command at a time.
local function run(args, what: string, o)
    if job:peek() then
        return
    end
    o = o or {}
    local shown = {}
    for _, a in args do
        table.insert(shown, quoted(a))
    end
    add("kulisa " .. table.concat(shown, " "), "command")
    local id, err = launcher.start(args, o.cwd)
    if not id then
        add(err, "bad")
        status:set(what .. " could not start.")
        flush_log()
        return
    end
    status:set(what .. "…")
    flush_log()
    job:set({ id = id, what = what, on_line = o.on_line, on_done = o.on_done })
end

local function stop()
    local j = job:peek()
    if j then
        j.stopped = true
        launcher.stop(j.id)
        status:set("Stopping…")
    end
end

kulisa.every(0.1, function()
    local j = job:peek()
    if not j then
        return
    end
    local r = launcher.poll(j.id)
    if r.lines and #r.lines > 0 then
        for _, line in r.lines do
            add(line)
            if j.on_line then
                j.on_line(line)
            end
        end
        flush_log()
    end
    if r.done then
        job:set(nil)
        local ok = r.code == 0
        local result = if ok then j.what .. " finished."
            elseif j.stopped then j.what .. " stopped."
            else j.what .. " stopped with an error."
        status:set(result)
        add(result, if ok or j.stopped then "ok" else "bad")
        flush_log()
        if j.on_done then
            j.on_done(ok)
        end
    end
end)

-- Every few seconds, so games made or deleted elsewhere show up.
kulisa.every(3, function()
    if not job:peek() then
        refresh()
    end
end)

-- What to do with a project ---------------------------------------------------------------

local function play(p)
    run({ "run", p.dir }, "Run")
end

local function play_web(p)
    local opened = false
    run({ "run", "--web", p.dir, "--port", "8091" }, "Run in browser", {
        on_line = function(line)
            local url = string.match(line, "at (http://%S+)")
            if url and not opened then
                opened = true
                launcher.open(url)
            end
        end,
    })
end

local function build(p, target: string)
    run({ "build", target, p.dir }, "Build for " .. TARGET_NAMES[target], {
        on_done = function(ok)
            if ok then
                add("The build is in " .. launcher.join(launcher.join(p.dir, "dist"), target), "ok")
                flush_log()
            end
        end,
    })
end

local function report(ok, err)
    if not ok then
        add(err, "bad")
        flush_log()
    end
end

-- Dialogs ---------------------------------------------------------------------------------

local dialog = ui.signal(nil)
local templates, templates_error = launcher.templates()
templates = templates or {}

local new_name = ui.signal("")
local template = ui.signal(if table.find(templates, "classic-vn") then "classic-vn" else templates[1])
local import_from = ui.signal("")
local projects_field = ui.signal("")
local editor_field = ui.signal("")

local function open_dialog(name: string)
    if name == "settings" then
        projects_field:set(settings.projects)
        editor_field:set(settings.editor)
    elseif name == "new" then
        new_name:set("")
    end
    dialog:set(name)
    ui.show("dialog")
end

local function close_dialog()
    dialog:set(nil)
    ui.hide("dialog")
    if kulisa.input.text_active() then
        kulisa.input.stop_text()
    end
end

-- A folder name from what was typed (no characters Windows refuses).
local function folder_name(name: string): string
    local s = string.gsub(name, '[<>:"/\\|%?%*]', "")
    return (string.gsub(s, "^%s+", ""):gsub("%s+$", ""))
end

local function create()
    local name = folder_name(new_name:peek())
    if name == "" then
        return
    end
    local dir = launcher.join(settings.projects, name)
    close_dialog()
    run({ "new", name, "--template", template:peek(), "--dir", dir }, "New project", {
        on_done = function(ok)
            if ok then
                refresh()
                selected:set(dir)
            end
        end,
    })
end

local function import()
    local from = import_from:peek()
    if from == "" then
        return
    end
    local made, err = launcher.mkdir(settings.projects)
    if not made then
        return report(false, err)
    end
    close_dialog()
    local into = nil
    run({ "import", from, "--template", template:peek() }, "Import", {
        cwd = settings.projects,
        on_line = function(line)
            into = into or string.match(line, "^Imported .- into (.-): %d+ story files")
        end,
        on_done = function(ok)
            refresh()
            if ok and into then
                selected:set(launcher.join(settings.projects, launcher.name(into) or into))
            end
        end,
    })
end

local function pick_into(field, title: string)
    local start = field:peek()
    local dir = launcher.pick_folder(title, if start ~= "" then start else settings.projects)
    if dir then
        field:set(dir)
    end
end

local function choose_projects_folder()
    local dir = launcher.pick_folder("Projects folder", settings.projects)
    if dir then
        settings.projects = dir
        save_settings()
        refresh()
    end
end

local function template_list()
    local items = {}
    for _, t in templates do
        table.insert(items, ui.button({
            key = t,
            padding = { 8, 14 },
            background = "gui/round.png",
            slice = 8,
            tint = C.raised,
            hover_tint = C.hover,
            selected = template() == t,
            selected_tint = C.accent,
            cursor = "pointer",
            on_click = function()
                template:set(t)
            end,
            label(t, { size = 14 }),
        }))
    end
    if templates_error then
        table.insert(items, label(plain(templates_error), { color = C.bad, size = 13, width = "fill" }))
    end
    return ui.row({ gap = 8, items })
end

local function field_label(text: string)
    return label(text, { size = 13, color = C.faint })
end

local function dialog_new()
    local name = folder_name(new_name())
    return {
        bold("New project", { size = 22 }),
        field_label("Name"),
        input("new_name", new_name, "My game", { on_submit = create }),
        field_label("Template"),
        template_list(),
        label(
            if name ~= "" then plain("Creates " .. launcher.join(settings.projects, name)) else " ",
            { size = 13, color = C.faint, width = "fill" }
        ),
        ui.row({
            width = "fill",
            gap = 10,
            ui.spacer({}),
            button("Cancel", close_dialog),
            button("Create", create, { primary = true, disabled = name == "" }),
        }),
    }
end

local function dialog_import()
    return {
        bold("Import a Ren'Py game", { size = 22 }),
        label(
            "Converts its scripts to Kulisa stories and copies its images and sounds into a new game in "
                .. plain(settings.projects)
                .. ". IMPORT.md in the new game lists what needs a look.",
            { size = 14, color = C.faint, width = "fill" }
        ),
        field_label("Ren'Py project folder"),
        ui.row({
            width = "fill",
            gap = 8,
            input("import_from", import_from, "C:\\Games\\my-renpy-game"),
            button("Browse…", function()
                pick_into(import_from, "Ren'Py project folder")
            end),
        }),
        field_label("Template"),
        template_list(),
        ui.row({
            width = "fill",
            gap = 10,
            ui.spacer({}),
            button("Cancel", close_dialog),
            button("Import", import, { primary = true, disabled = import_from() == "" }),
        }),
    }
end

local function dialog_settings()
    return {
        bold("Settings", { size = 22 }),
        field_label("Projects folder"),
        ui.row({
            width = "fill",
            gap = 8,
            input("projects", projects_field, launcher.home),
            button("Browse…", function()
                pick_into(projects_field, "Projects folder")
            end),
        }),
        field_label("Editor command (opens a game's folder)"),
        input("editor", editor_field, "code"),
        label("Runs: " .. plain(launcher.kulisa), { size = 12, color = C.faint, width = "fill" }),
        ui.row({
            width = "fill",
            gap = 10,
            ui.spacer({}),
            button("Cancel", close_dialog),
            button("Save", function()
                local dir = projects_field:peek()
                settings.projects = if dir ~= "" then dir else launcher.home
                settings.editor = editor_field:peek()
                save_settings()
                close_dialog()
                refresh()
            end, { primary = true }),
        }),
    }
end

ui.screen("dialog", function()
    local d = dialog()
    local body = if d == "new" then dialog_new() elseif d == "import" then dialog_import() else dialog_settings()
    return ui.box({
        width = "fill",
        height = "fill",
        background = "#000000a8",
        ui.column({
            anchor = "center",
            width = 600,
            padding = 26,
            gap = 12,
            background = "gui/round.png",
            slice = 8,
            tint = C.panel,
            body,
        }),
    })
end, { z = 200, modal = true })

kulisa.on("key", function(key)
    if key == "escape" and dialog:peek() and not kulisa.input.text_active() then
        close_dialog()
    end
end)

-- The main screen -------------------------------------------------------------------------

local function header()
    return ui.row({
        width = "fill",
        height = 64,
        padding = { 0, 20 },
        gap = 12,
        align = "center",
        background = C.panel,
        ui.image({ image = "gui/logo.png", width = 32, height = 32 }),
        bold("Kulisa", { size = 21 }),
        ui.spacer({}),
        button("New project", function()
            open_dialog("new")
        end, { primary = true }),
        button("Import Ren'Py", function()
            open_dialog("import")
        end),
        button("Settings", function()
            open_dialog("settings")
        end),
    })
end

local function sidebar(list, sel)
    local items = {}
    for _, p in list do
        local sub = p.folder or ""
        if p.version then
            sub ..= "  ·  " .. p.version
        end
        table.insert(items, ui.button({
            key = p.dir,
            width = "fill",
            padding = { 10, 12 },
            background = "gui/round.png",
            slice = 8,
            tint = "#00000000",
            hover_tint = C.hover,
            selected = p.dir == sel,
            selected_tint = C.selected,
            cursor = "pointer",
            on_click = function()
                selected:set(p.dir)
            end,
            ui.column({
                width = "fill",
                gap = 3,
                bold(plain(p.title or p.folder or p.dir), { size = 15, width = "fill" }),
                label(plain(sub), { size = 12, color = if p.error then C.bad else C.faint, width = "fill" }),
            }),
        }))
    end
    return ui.column({
        width = 300,
        height = "fill",
        padding = 14,
        gap = 10,
        background = C.panel,
        label("PROJECTS", { size = 12, color = C.faint }),
        ui.scroll({ width = "fill", height = "fill", ui.column({ width = "fill", gap = 4, items }) }),
        label(plain(settings.projects), { size = 12, color = C.faint, width = "fill" }),
        ui.row({
            gap = 8,
            button("Change folder", choose_projects_folder, { size = 13 }),
            button("Refresh", refresh, { size = 13 }),
        }),
    })
end

local function empty()
    return ui.column({
        width = "fill",
        gap = 8,
        bold("No games here yet", { size = 26 }),
        label(
            plain(settings.projects)
                .. " has no Kulisa games. Make one with New project, bring one over with Import Ren'Py, or point Settings at the folder your games are in.",
            { size = 15, color = C.faint, width = "fill" }
        ),
    })
end

local function details(p, busy: boolean)
    local builds = {}
    for _, t in TARGETS do
        table.insert(builds, button(TARGET_NAMES[t], function()
            build(p, t)
        end, { key = "build-" .. t, disabled = busy, size = 14 }))
    end
    local dist = launcher.join(p.dir, "dist")
    return ui.column({
        width = "fill",
        gap = 16,
        ui.column({
            width = "fill",
            gap = 4,
            bold(plain(p.title or p.folder), { size = 30, width = "fill" }),
            label(plain(p.dir), { size = 13, color = C.faint, width = "fill" }),
            p.error and label(plain(p.error), { size = 13, color = C.bad, width = "fill" }),
        }),
        ui.row({
            gap = 10,
            button("Run", function()
                play(p)
            end, { primary = true, disabled = busy }),
            button("Run in browser", function()
                play_web(p)
            end, { disabled = busy }),
            button("Check", function()
                run({ "check", p.dir }, "Check")
            end, { disabled = busy }),
            button("Open in editor", function()
                report(launcher.edit(p.dir, settings.editor))
            end),
            button("Open folder", function()
                report(launcher.open(p.dir))
            end),
        }),
        ui.row({
            gap = 8,
            align = "center",
            label("Build", { size = 13, color = C.faint, width = 52 }),
            builds,
            launcher.exists(dist) and button("Open builds", function()
                report(launcher.open(dist))
            end, { size = 14 }),
        }),
    })
end

local function output(busy: boolean)
    return ui.column({
        width = "fill",
        height = "fill",
        padding = 14,
        gap = 8,
        background = "gui/round.png",
        slice = 8,
        tint = C.panel,
        ui.row({
            width = "fill",
            gap = 10,
            align = "center",
            bold("Output", { size = 14 }),
            label(plain(status()), { size = 13, color = C.faint }),
            ui.spacer({}),
            busy and button("Stop", stop, { size = 13 }),
            button("Clear", function()
                table.clear(lines)
                flush_log()
            end, { size = 13 }),
        }),
        ui.scroll({
            width = "fill",
            height = "fill",
            start = "end",
            ui.text({ id = "log", text = log(), font = FONT, size = 13, color = C.faint, width = "fill" }),
        }),
    })
end

ui.screen("main", function()
    local list = projects()
    local sel = selected()
    local busy = job() ~= nil
    local current = nil
    for _, p in list do
        if p.dir == sel then
            current = p
        end
    end
    return ui.column({
        width = "fill",
        height = "fill",
        background = C.bg,
        header(),
        ui.row({
            width = "fill",
            height = "fill",
            sidebar(list, sel),
            ui.column({
                width = "fill",
                height = "fill",
                padding = 24,
                gap = 20,
                if current then details(current, busy) else empty(),
                output(busy),
            }),
        }),
    })
end)

refresh()
ui.show("main")

