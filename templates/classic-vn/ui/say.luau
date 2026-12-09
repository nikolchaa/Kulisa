-- The text box: the speaker's name box and the line, with a click-to-continue arrow.
-- Laid out in the safe area (clear of notches and system bars), no wider than 88% of the
-- design width, so lines keep a readable length on ultrawide screens.

local config = require("game/config")
local prefs = require("game/prefs")
local stage = require("game/stage")
local state = require("game/state")
local style = require("ui/style")
local theme = require("game/theme")

local ui = kulisa.ui
local t = kulisa.t
local c = config.colors

-- The text box as game/theme.luau describes it: full width at the bottom of the screen, the
-- name and the line placed in it.
local function themed_box(line, name, who, busy, cps, scale)
    local box = theme.textbox or {}
    local nm = theme.name or {}
    local dl = theme.dialogue or {}
    local height = (box.height or style.size(250)) * math.max(1, scale)
    local name_box = nm.box or {}
    return ui.box({
        anchor = "bottom",
        width = "100%",
        height = height,
        background = if prefs.get("solid_box") then c.ink else (box.image or box.color),
        slice = if prefs.get("solid_box") then nil else box.slice,
        name and ui.box({
            x = nm.x or style.size(48),
            y = nm.y or 0,
            background = name_box.image,
            slice = name_box.slice,
            padding = name_box.padding,
            ui.text({
                text = name,
                size = (nm.size or style.size(config.text.name_size)) * scale,
                font = theme.font(nm.font) or config.font,
                color = nm.color or who.color or c.paper,
            }),
        }),
        not busy and ui.text({
            id = "what",
            -- A new key per line restarts the typewriter, even for repeated text.
            key = tostring(line and line.n or 0),
            text = line and line.text or "",
            x = dl.x or style.size(48),
            y = dl.y or style.size(60),
            width = dl.width or (config.display.width - 2 * (dl.x or style.size(48))),
            size = (dl.size or style.size(config.text.size)) * scale,
            line_height = dl.line_height or config.text.line_height,
            font = theme.font(dl.font) or config.font,
            color = dl.color or c.paper,
            cps = cps,
        }),
        not theme.ctc and ui.image({
            image = "gui/ctc.png",
            anchor = "bottom_right",
            margin = style.size(24),
            width = style.size(24),
            height = style.size(24),
            tint = c.accent,
            visible = state.ctc() and not busy,
        }),
    })
end

-- The click-to-continue mark of game/theme.luau, in a screen of its own so its motion redraws
-- only this. The icon (or the text, without one) fades between 0.2 and 0.9 every two seconds
-- and bobs 10 pixels, as Ren'Py games often do.
local fade = ui.signal(1)
local bob = ui.signal(0)
local moving = false
ui.screen("ctc", function()
    local mark = theme.ctc
    local on = mark and state.ctc() and state.window() and not state.hidden() and not state.busy()
    local animate = mark and mark.pulse ~= false
    if on and animate and not moving then
        moving = true
        local started = kulisa.now()
        local timer
        timer = kulisa.every(1 / 30, function()
            if not (state.ctc:peek() and state.window:peek()) then
                moving = false
                timer.cancel()
                return
            end
            local tri = function(period)
                local p = ((kulisa.now() - started) % period) / period
                return 1 - math.abs(2 * p - 1)
            end
            fade:set(0.2 + 0.7 * tri(2))
            -- 0, 10, 0, -10 over 1.2 seconds.
            local p = ((kulisa.now() - started) % 1.2) / 1.2
            bob:set(10 * math.sin(p * 2 * math.pi))
        end)
    end
    if not on then
        return ui.box({ visible = false })
    end
    local color = mark.color or c.accent
    local icon = mark.icon and ui.text({
        text = mark.icon,
        font = theme.font(mark.icon_font) or config.font,
        size = mark.icon_size or mark.size or style.size(24),
        color = color,
        opacity = if animate then fade() else 1,
        y = if animate then bob() else 0,
    })
    return ui.box({
        ui.row({
            anchor = { mark.x or 0.96, mark.y or 0.96 },
            gap = mark.gap or 10,
            align = "end",
            icon,
            mark.text and ui.text({
                text = t(mark.text),
                font = theme.font(mark.font) or config.font,
                size = mark.size or style.size(24),
                color = color,
                opacity = if animate and not icon then fade() else 1,
            }),
        }),
    })
end, { z = 105, area = "safe" })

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
    if theme.textbox or theme.dialogue then
        return ui.box({
            visible = shown,
            themed_box(line, name, who, busy, cps, scale),
            portrait,
        })
    end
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
