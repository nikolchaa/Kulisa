-- Classic VN template: a Ren'Py-style visual novel interface built only with the public
-- Kulisa API. Edit kulisa.toml and game/config.luau first; the screens are in ui/, the story in story/.
--
-- Controls
--   Advance: click, tap, Space, Enter. Back: wheel up, Page Up (wheel down, Page Down roll
--   forward). Skip: Tab toggles, Ctrl skips while held. Auto: A. Hide the interface: H or
--   middle click. Game menu: Escape, right click, long press, Android back. History: swipe
--   down. Touch screens can roll back by tapping the side set in Preferences.
--   Menus and choices: arrow keys or the d-pad / left stick move, Enter or A picks.
--   Gamepad in the story: A advance, B or Start menu, X auto, Y history, LB back, RB skip
--   (hold RT to skip), Back/Select hides the interface. In the game menu LB and RB switch
--   section, B closes it.

local config = require("game/config")

kulisa.save.setup({ version = config.save_version })
for _, f in config.fonts do
    kulisa.load_font(f)
end
kulisa.screen.clear = config.colors.ink

local actions = require("game/actions")
local flow = require("game/flow")
local prefs = require("game/prefs")
local voice = require("game/voice")
local stage = require("game/stage")
local state = require("game/state")
require("ui/say")
require("ui/choice")
require("ui/prompt")
require("ui/quick")
require("ui/game_menu")
require("ui/main_menu")
local overlays = require("ui/overlays")

prefs.load()
require("game/tilt").start()

-- Story events ---------------------------------------------------------------------------

kulisa.on("say", flow.say)
kulisa.on("menu", flow.menu)
kulisa.on("input", flow.input)
kulisa.on("stage", stage.event)
kulisa.on("restore", function(s)
    stage.restore(s)
    flow.restored()
end)
kulisa.on("pause", function()
    state.ctc:set(false)
end)
kulisa.on("movie", function(file)
    state.ctc:set(false)
    -- Skipping passes over videos too.
    if state.mode:peek() == "skip" then
        kulisa.after(0, kulisa.story.next)
        return
    end
    kulisa.video.cutscene(file, { on_done = kulisa.story.next })
end)
kulisa.on("end", function()
    actions.main_menu()
end)

-- Input ----------------------------------------------------------------------------------

local function playing(): boolean
    return state.started and state.menu:peek() == nil and not kulisa.ui.shown("confirm")
end

kulisa.on("tap", function(x)
    if not playing() then
        return
    end
    local side = prefs.get("rollback_side")
    if kulisa.screen.touch and side ~= "disable" then
        local vx, _, vw = kulisa.screen:visible()
        local edge = vw * 0.2
        if (side == "left" and x < vx + edge) or (side == "right" and x > vx + vw - edge) then
            flow.rollback()
            return
        end
    end
    flow.advance()
end)

kulisa.on("swipe", function(dir)
    if playing() and dir == "down" then
        actions.open_menu("history")
    end
end)

kulisa.on("long_press", function()
    if playing() then
        actions.open_menu("save")
    end
end)

kulisa.on("press", function(_, _, button)
    if button == "right" then
        actions.toggle_menu("save")
    elseif button == "middle" then
        actions.toggle_hidden()
    end
end)

kulisa.on("wheel", function(lines)
    if not playing() then
        return
    end
    if lines > 0 then
        flow.rollback()
    else
        flow.roll_forward()
    end
end)

-- Live reload (`kulisa run`): a script change restarts the game; go back to the same line.
kulisa.on("reload", function(slot)
    if slot then
        actions.load(slot)
    end
end)

kulisa.on("key", function(key)
    -- Keys typed into a field (the `input` prompt) are the field's.
    if kulisa.input.text_active() then
        return
    end
    if key == "escape" or key == "back" then
        actions.toggle_menu("save")
        return
    end
    if key == "v" then
        voice.toggle()
        return
    end
    if not playing() then
        return
    end
    if key == "space" or key == "enter" then
        flow.advance()
    elseif key == "tab" then
        flow.toggle("skip")
    elseif key == "a" then
        flow.toggle("auto")
    elseif key == "h" then
        actions.toggle_hidden()
    elseif key == "pageup" then
        flow.rollback()
    elseif key == "pagedown" then
        flow.roll_forward()
    elseif state.choices then
        local n = tonumber(key)
        local item = n and state.choices.items[n]
        if item then
            flow.choose(item.index)
        end
    end
end)

-- Gamepad: the d-pad and left stick move through menus and choices (the engine takes them
-- while a menu is up); these are the rest. In the game menu LB and RB change section.
kulisa.on("pad_press", function(button)
    if kulisa.ui.shown("confirm") then
        if button == "b" then
            kulisa.ui.hide("confirm")
        end
        return
    end
    if state.menu:peek() ~= nil then
        if button == "b" or button == "start" then
            actions.close_menu()
        elseif button == "lb" then
            actions.cycle_menu(-1)
        elseif button == "rb" then
            actions.cycle_menu(1)
        end
        return
    end
    if not playing() then
        if button == "start" and state.started then
            actions.open_menu("save")
        end
        return
    end
    if button == "a" then
        flow.advance()
    elseif button == "b" or button == "start" then
        actions.open_menu("save")
    elseif button == "x" then
        flow.toggle("auto")
    elseif button == "y" then
        actions.open_menu("history")
    elseif button == "lb" then
        flow.rollback()
    elseif button == "rb" then
        flow.toggle("skip")
    elseif button == "back" then
        actions.toggle_hidden()
    end
end)

-- Start ----------------------------------------------------------------------------------

kulisa.story.load()
stage.scene(require("game/config").menu_background)
-- The first scenes decode while the player looks at the menu, and so do the pictures of the
-- in-game screens (text box, choices, quick menu), so the first line and menu do not wait.
stage.predict("start")
do
    local function images(t, out)
        for _, v in t do
            if type(v) == "table" then
                images(v, out)
            elseif type(v) == "string" and (v:match("%.png$") or v:match("%.jpg$") or v:match("%.webp$")) then
                table.insert(out, v)
            end
        end
        return out
    end
    local gui = {}
    for _, path in images(require("game/theme"), { "gui/textbox.png", "gui/namebox.png", "gui/round.png", "gui/ctc.png" }) do
        if kulisa.exists(path) then
            table.insert(gui, path)
        end
    end
    kulisa.preload(gui)
end
kulisa.ui.show("main_menu")
overlays.check_rotation()
