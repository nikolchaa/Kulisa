-- The look of the in-game screens: the text box, names, choices, the quick menu and the
-- click-to-continue mark. Everything is optional: leave a part out (or the whole table
-- empty) and the template's own look shows. `kulisa import` fills this from a Ren'Py game's
-- gui.rpy and screens, so an imported game keeps its look.
--
-- Sizes and positions are in the game's pixels (kulisa.toml's [display] size). Fonts are font
-- files; colors are "#rrggbb" or "#rrggbbaa". Images are nine-sliced when `slice` is given
-- ({ left, top, right, bottom } in image pixels), and stretched otherwise.
--
-- theme.textbox = {
--     image = "gui/textbox.png", -- or color = "#000000aa"
--     height = 278,               -- from the bottom edge of the screen, full width
--     slice = nil,
-- }
-- theme.name = {
--     x = 450, y = 12,            -- in the text box
--     font = "fonts/Hack-Regular.ttf", size = 40,
--     color = "#002ead",          -- for characters without a color of their own
--     box = { image = "gui/namebox.png", slice = { 5, 5, 5, 5 }, padding = { 5, 5, 5, 5 } },
-- }
-- theme.dialogue = { x = 450, y = 75, width = 1116, font = "fonts/Lato-Regular.ttf", size = 33, color = "#404040" }
-- theme.choice = {
--     y = 405,                    -- the middle of the column
--     spacing = 33, width = 1185,
--     idle = "gui/button/choice_idle_background.png", hover = "gui/button/choice_hover_background.png",
--     slice = { 150, 8, 150, 8 }, padding = { 8, 150, 8, 150 },
--     font = "fonts/Lato-Regular.ttf", size = 33,
--     color = "#404040", hover_color = "#ffffff", chosen_color = nil,
--     -- or colors instead of images: fill = "#ffffff20", hover_fill = "#ffffff60"
-- }
-- theme.quick = {
--     items = { { label = "Back", action = "back", icon = "\u{e9a0}" }, ... },
--     -- actions: back, history, skip, auto, save, load, quick_save, quick_load, prefs, menu, hide
--     x = 0.55, y = 0.98,         -- where the row is aligned, 0..1 of the screen
--     spacing = 0, font = "fonts/saxmono.ttf", size = 25, icon_font = "fonts/icomoon.ttf",
--     color = "#666666", hover_color = "#002ead", selected_color = "#002ead",
--     idle = nil, hover = nil, slice = nil, padding = { 6, 15, 0, 15 },
-- }
-- theme.ctc = {
--     -- Without it, a themed text box shows no mark (as in Ren'Py's own screens).
--     text = "Click to continue", font = "fonts/saxmono.ttf", size = 24, color = "#002ead",
--     icon = "\u{e92c}", icon_font = "fonts/icomoon.ttf", icon_size = 40,
--     x = 0.96, y = 0.96,         -- where it is aligned, 0..1 of the screen
--     pulse = true,               -- fades in and out
-- }

local theme = {}

-- Font families by file, loaded once.
local families = {}

-- The family name of a font file (loading it the first time), or nil for nil.
function theme.font(path: string?): string?
    if path == nil then
        return nil
    end
    if families[path] == nil then
        local ok, names = pcall(kulisa.load_font, path)
        families[path] = if ok and names and names[1] then names[1] else false
        if not ok then
            print(`theme: cannot load font {path}: {names}`)
        end
    end
    return families[path] or nil
end

return theme
