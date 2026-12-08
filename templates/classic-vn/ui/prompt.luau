-- The story's `input` prompts: the question shows in the text box, and a field above it takes
-- the answer (Ren'Py's renpy.input). Typing starts at once; Enter answers.

local config = require("game/config")
local flow = require("game/flow")
local state = require("game/state")
local style = require("ui/style")

local ui = kulisa.ui
local c = config.colors

ui.screen("prompt", function(props)
    return ui.box({
        visible = not state.hidden(),
        ui.input({
            id = "answer",
            value = props.value,
            edit = true,
            max_length = config.input_length,
            on_submit = flow.answer,
            anchor = "center",
            y = -style.size(90),
            width = style.size(820),
            padding = style.size(18),
            background = "gui/round.png",
            slice = 16,
            slice_scale = style.design,
            tint = "#1d1c25e6",
            hover_tint = "#3a2a2af0",
            selected_tint = "#3a2a2af0",
            size = style.size(36),
            font = config.font,
            align = "center",
            color = c.paper,
        }),
    })
end, { z = 120, area = "design" })

return {}
