-- The text box: the speaker's name box and the line, with a click-to-continue arrow.
-- Laid out in the safe area (clear of notches and system bars), no wider than 88% of the
-- design width, so lines keep a readable length on ultrawide screens.

local config = require("game/config")
local prefs = require("game/prefs")
local stage = require("game/stage")
local state = require("game/state")
local style = require("ui/style")

local ui = kulisa.ui
local t = kulisa.t
local c = config.colors

ui.screen("say", function(props)
    local line = props and props.line or state.line
    prefs.changed()
    local scale = prefs.get("text_scale")
    local shown = state.window() and not state.hidden() and line ~= nil
    -- During a transition the box stays up but the next line waits for it, as in Ren'Py.
    local busy = state.busy()
    local who = line and line.who
    local cps = if props and props.instant or state.mode() == "skip" then 0 else prefs.get("cps")
    local name = not busy and who and t(who.name or who.id)
    -- A name that fills in empty (`Character("[player_name]")` before it is set) shows no box.
    if name == "" then
        name = nil
    end
    -- The speaker's side image (config.side_images), drawn at its own size at the bottom left.
    local side = not busy and who and stage.side(who.image or who.id)
    local side_size = side and kulisa.load_image(side[1])
    local portrait = side and ui.box({ anchor = "bottom_left", width = side_size.width, height = side_size.height })
    if portrait then
        for i, path in side do
            portrait[i] = ui.image({ image = path, width = side_size.width, height = side_size.height })
        end
    end
    -- Text starts right of the portrait, where the box would otherwise put it under it.
    local box_left = config.display.width * 0.06
    local indent = if side_size then math.max(style.size(48), side_size.width - box_left + style.size(24)) else style.size(48)
    return ui.box({
        visible = shown,
        ui.box({
            anchor = "bottom",
            width = "88%",
            max_width = config.display.width * 0.88,
            -- Bigger text gets a taller box, so long lines still fit.
            height = style.size(250) * scale,
            y = -style.size(62),
            background = if prefs.get("solid_box") then c.ink else "gui/textbox.png",
            slice = if prefs.get("solid_box") then nil else 20,
            slice_scale = if prefs.get("solid_box") then nil else style.design,
            padding = { style.size(34), style.size(48), style.size(34), indent },
            name and ui.box({
                x = indent - style.size(48),
                y = -style.size(86),
                background = "gui/namebox.png",
                slice = 14,
                slice_scale = style.design,
                padding = { style.size(8), style.size(22) },
                style.label(`\{b}{name}\{/b}`, { size = style.size(config.text.name_size), color = who.color or c.paper }),
            }),
            not busy and ui.text({
                id = "what",
                -- A new key per line restarts the typewriter, even for repeated text.
                key = tostring(line and line.n or 0),
                text = line and line.text or "",
                width = "fill",
                size = style.size(config.text.size) * scale,
                line_height = config.text.line_height,
                font = config.font,
                color = c.paper,
                cps = cps,
            }),
            ui.image({
                image = "gui/ctc.png",
                anchor = "bottom_right",
                width = style.size(24),
                height = style.size(24),
                tint = c.accent,
                visible = state.ctc() and not busy,
            }),
        }),
        portrait,
    })
end, { z = 100, area = "safe" })

return {}
