-- The quick menu under the text box, and the t("Skipping") / t("Auto") indicator.

local actions = require("game/actions")
local config = require("game/config")
local flow = require("game/flow")
local state = require("game/state")
local style = require("ui/style")
local theme = require("game/theme")

local ui = kulisa.ui
local t = kulisa.t
local c = config.colors

-- What each quick-menu action does, and whether it shows as selected or disabled.
local ACTIONS = {
    back = { run = flow.rollback, disabled = function()
        return not kulisa.story.can_rollback()
    end },
    history = { run = function()
        actions.open_menu("history")
    end },
    skip = { run = function()
        flow.toggle("skip")
    end, selected = function()
        return state.mode() == "skip"
    end },
    auto = { run = function()
        flow.toggle("auto")
    end, selected = function()
        return state.mode() == "auto"
    end },
    save = { run = function()
        actions.open_menu("save")
    end },
    load = { run = function()
        actions.open_menu("load")
    end },
    quick_save = { run = actions.quick_save },
    quick_load = { run = actions.quick_load, disabled = function()
        return not kulisa.save.exists("quick")
    end },
    prefs = { run = function()
        actions.open_menu("prefs")
    end },
    menu = { run = function()
        actions.open_menu("save")
    end },
    hide = { run = function()
        state.hidden:set(true)
    end },
}

-- The quick menu game/theme.luau describes.
local function themed_row()
    local th = theme.quick
    local font = theme.font(th.font) or config.font
    local icon_font = theme.font(th.icon_font)
    local row = {
        anchor = { th.x or 0.5, th.y or 1 },
        gap = th.spacing or 0,
        background = th.background,
        slice = th.background_slice,
        padding = th.background_padding,
    }
    for _, item in th.items do
        local a = ACTIONS[item.action]
        if a == nil or (item.action == "back" and not config.rollback) then
            continue
        end
        local label = t(item.label or item.action)
        if item.icon and icon_font then
            label = `\{font={icon_font}}{item.icon}\{/font} {label}`
        end
        table.insert(row, ui.button({
            on_click = a.run,
            selected = a.selected and a.selected(),
            disabled = a.disabled and a.disabled(),
            padding = th.padding or { style.size(6), style.size(10) },
            background = th.idle,
            hover_background = th.hover,
            slice = th.slice,
            ui.text({
                text = label,
                size = th.size or style.size(22),
                font = font,
                color = th.color or c.idle,
                hover_color = th.hover_color or c.accent,
                selected_color = th.selected_color or th.hover_color or c.paper,
                disabled_color = th.disabled_color or c.disabled,
            }),
        }))
    end
    return ui.row(row)
end

ui.screen("quick", function()
    local mode = state.mode()
    local size = style.size(22)
    local function b(text, f, opts)
        opts = opts or {}
        opts.size = size
        return style.button(text, f, opts)
    end
    return ui.box({
        visible = not state.hidden() and state.menu() == nil,
        theme.quick and themed_row(),
        not theme.quick and ui.row({
            anchor = "bottom",
            y = -style.size(2),
            gap = style.size(22),
            -- Readable over any scene.
            background = "gui/round.png",
            slice = 16,
            slice_scale = style.design,
            tint = "#111116b8",
            padding = { style.size(4), style.size(16) },
            config.rollback and b(t("Back"), flow.rollback, { disabled = not kulisa.story.can_rollback() }),
            b(t("History"), function()
                actions.open_menu("history")
            end),
            b(t("Skip"), function()
                flow.toggle("skip")
            end, { selected = mode == "skip" }),
            b(t("Auto"), function()
                flow.toggle("auto")
            end, { selected = mode == "auto" }),
            b(t("Save"), function()
                actions.open_menu("save")
            end),
            b(t("Q.Save"), actions.quick_save),
            b(t("Q.Load"), actions.quick_load),
            b(t("Prefs"), function()
                actions.open_menu("prefs")
            end),
        }),
        mode ~= "normal" and ui.box({
            anchor = "top_left",
            margin = style.size(20),
            background = "gui/round.png",
            slice = 16,
            slice_scale = style.design,
            tint = "#111116cc",
            padding = { style.size(8), style.size(18) },
            style.label(if mode == "skip" then t("Skipping") else t("Auto"), { size = style.size(24), color = config.colors.accent }),
        }),
    })
end, { z = 110, area = "safe" })

return {}
