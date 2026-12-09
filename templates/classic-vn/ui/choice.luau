-- Menu choices: centered cards, or the buttons game/theme.luau describes. Choices picked in an
-- earlier playthrough are dimmer.

local config = require("game/config")
local flow = require("game/flow")
local state = require("game/state")
local style = require("ui/style")
local theme = require("game/theme")

local ui = kulisa.ui
local c = config.colors

-- A choice as game/theme.luau describes it: a button with an image or color per state.
local function themed(item, first)
    local th = theme.choice
    return ui.button({
        key = tostring(item.index),
        on_click = function()
            flow.choose(item.index)
        end,
        -- Keyboard and gamepad start on the first choice.
        autofocus = first,
        width = th.width,
        padding = th.padding or { style.size(8), style.size(20) },
        background = th.idle or th.fill,
        hover_background = th.hover or th.hover_fill,
        slice = th.slice,
        ui.text({
            text = item.text,
            width = "fill",
            align = th.align or "center",
            size = th.size or style.size(32),
            font = theme.font(th.font) or config.font,
            color = if item.chosen and th.chosen_color then th.chosen_color else (th.color or c.paper),
            hover_color = th.hover_color or c.paper,
        }),
    })
end

ui.screen("choice", function(props)
    local cards = {}
    for _, item in props.items do
        local first = item.index == props.items[1].index
        if theme.choice then
            table.insert(cards, themed(item, first))
            continue
        end
        table.insert(cards, style.card(function()
            flow.choose(item.index)
        end, {
            key = tostring(item.index),
            width = style.size(820),
            padding = style.size(18),
            autofocus = first,
        }, {
            ui.text({
                text = item.text,
                width = "fill",
                align = "center",
                size = style.size(32),
                font = config.font,
                color = if item.chosen then c.haze else c.paper,
                hover_color = c.paper,
            }),
        }))
    end
    local th = theme.choice
    return ui.box({
        visible = not state.hidden(),
        ui.column({
            -- Themed: the column's middle at `y` (Ren'Py's choice_vbox ypos and yanchor 0.5).
            anchor = "center",
            y = if th and th.y then th.y - config.display.height / 2 else -style.size(90),
            gap = if th then (th.spacing or style.size(18)) else style.size(18),
            align = "center",
            cards,
        }),
    })
end, { z = 120, area = "design", nav = true })

return {}
