-- The stage: the background and character sprites the story's scene/show/hide lines ask
-- for, and transitions for `with`.
--
-- Images are found by name, as in Ren'Py: `show kitty happy` shows images/kitty happy.png,
-- `scene bg kitchen` shows images/bg kitchen.png. The first word is the tag: showing
-- `kitty neutral` replaces `kitty happy`. `scene black` and the other config.solids need no image.
-- Characters stand on the bottom edge, scaled by config.sprite_scale (per tag).
--
-- Layered characters are a folder: images/kitty/base.png, then a folder per layer with a png per
-- look, like images/kitty/face/happy.png. `show kitty happy blush` picks those looks, and a
-- layer's default.png shows when none is asked for. Layers stack by folder name.
-- config.looks lets one look stand for several (see game/config.luau).
-- As in Ren'Py, a layer keeps its look until a later `show` asks for another one in it, or
-- `hide` or `scene` takes the character off: after `show kitty happy`, `show kitty blush`
-- stays happy.
--
-- Sprite sheets: config.sheets["kitty walk"] = { cols = 4, rows = 2, fps = 8 } plays
-- images/kitty walk.png (see kulisa.frames). config.frames plays several images as one.
--
-- Where everything stands and how it moves is in game/moves.luau.

local config = require("game/config")
local moves = require("game/moves")
local prefs = require("game/prefs")
local state = require("game/state")
local tilt = require("game/tilt")

local stage = {}

-- Backgrounds and characters are layers of their own: tilt parallax (game/tilt.luau) moves
-- the camera, and backgrounds follow it less than characters.
local bg_layer = kulisa.layer({ z = 0 })
local sprite_layer = kulisa.layer({ z = 1 })
tilt.attach(bg_layer)
local W, H = config.display.width, config.display.height

-- A game/config.luau from before Kulisa 0.4 does not have these.
config.background_positions = config.background_positions or {}
config.solids = config.solids or { black = "#000000", white = "#ffffff" }
config.frames = config.frames or {}

-- What is on stage: the scene's background, and the characters by tag. An entry has the `words` it
-- is shown with, its `picture` (`width` by `height` on the stage), and two groups around that:
-- `effect`, which `animate` moves, and `holder`, which stands where the `pose` says.
local background = nil
local shown = {}
local order = 0
-- What the next `with` is about: where characters stood before, by tag, and what went off stage.
local before, leaving = nil, {}
-- Changes with transitions that wait for the one before them to end.
local waiting = {}

local function image_path(name: string): string?
    for _, path in { `images/{name}.png`, `images/{name}.jpg`, `images/{name}.webp` } do
        if kulisa.exists(path) then
            return path
        end
    end
    return nil
end

-- Whether there is a picture called so.
local function exists(name: string): boolean
    return config.frames[name] ~= nil or image_path(name) ~= nil
end

-- The names of the pictures of each tag: `kitty happy` for images/kitty happy.png.
local names_of = nil

local function names_with(tag: string)
    if not names_of then
        names_of = {}
        local function note(name: string)
            local first = name:split(" ")[1]
            names_of[first] = names_of[first] or {}
            table.insert(names_of[first], name)
        end
        for _, path in kulisa.list("images") do
            local name = path:match("^images/([^/]+)%.%a+$")
            if name then
                note(name)
            end
        end
        for name in config.frames do
            note(name)
        end
    end
    return names_of[tag] or {}
end

-- The name of the picture for `words`, as in Ren'Py: the one called so, or the one that has them
-- all and no others but words from `earlier` shows, where later ones count more. So `show kitty
-- at left` keeps her happy when there is no plain kitty.png.
--
-- Or else the longest start of the words that is one (`bg park night` without its own image shows
-- `bg park`), so a missing variant shows its plain image. Says once which name was missing (unless
-- `quiet`).
local missing_told = {}
local function picture_name(words, earlier, quiet: boolean?): string?
    local asked = table.concat(words, " ")
    if exists(asked) then
        return asked
    end
    local best, most = nil, -1
    for _, name in names_with(words[1]) do
        local has = {}
        for _, word in name:split(" ") do
            has[word] = true
        end
        local all, score = true, 0
        for _, word in words do
            all = all and has[word]
            has[word] = nil
        end
        for i, word in earlier or {} do
            if has[word] then
                has[word] = nil
                score += 2 ^ i
            end
        end
        if all and next(has) == nil and score > most then
            best, most = name, score
        end
    end
    for n = #words - 1, 1, -1 do
        local start = table.concat(words, " ", 1, n)
        if not best and exists(start) then
            best = start
            if not quiet and not missing_told[asked] then
                missing_told[asked] = true
                print(`no image \`{asked}\`; showing \`{start}\``)
            end
        end
    end
    return best
end

-- The layers of images/<tag>/ as { name = { look = path } }, sorted by folder, or nil.
local function layer_folders(tag: string)
    if not kulisa.exists(`images/{tag}/base.png`) then
        return nil
    end
    local layers = {}
    for _, path in kulisa.list(`images/{tag}`) do
        local layer, look = path:match(`^images/{tag}/([^/]+)/([^/]+)%.png$`)
        if layer then
            layers[layer] = layers[layer] or {}
            layers[layer][look] = path
        end
    end
    return layers
end

-- The image of each layer for `words` (tag first), in stacking order, and the looks of
-- `words` no layer has. `earlier` holds looks asked for before, which `words` replace layer by
-- layer. A look named in config.looks[tag] stands for the looks it lists; its `default` entry
-- comes first of all. In a layer, the last look asked for wins, then the layer's default.png.
function stage.layer_images(words, layers, earlier)
    local tag = words[1]
    local aliases = (config.looks and config.looks[tag]) or {}
    local asked = {}
    local function add(look: string, depth: number)
        local more = aliases[look]
        if more and depth < 8 then
            for w in more:gmatch("%S+") do
                add(w, depth + 1)
            end
        else
            table.insert(asked, look)
        end
    end
    if aliases.default then
        add("default", 0)
    end
    for _, look in earlier or {} do
        add(look, 0)
    end
    for i = 2, #words do
        add(words[i], 0)
    end
    local names = {}
    for name in layers do
        table.insert(names, name)
    end
    table.sort(names)
    local images, used = {}, {}
    for _, name in names do
        local path = layers[name].default
        for _, look in asked do
            if layers[name][look] then
                path = layers[name][look]
                used[look] = true
            end
        end
        if path then
            table.insert(images, path)
        end
    end
    local missing = {}
    for i = 2, #words do
        if not used[words[i]] and not aliases[words[i]] then
            table.insert(missing, words[i])
        end
    end
    return images, missing
end

-- The images for `words`: one, the ones to stack for a layered character (the first of them sets
-- the size), or the ones that `frames` shows one after another. Nil when there are none.
local function find_images(words, earlier, quiet: boolean?)
    local tag = words[1]
    local layers = layer_folders(tag)
    if layers and not exists(table.concat(words, " ")) then
        local images, missing = stage.layer_images(words, layers, earlier)
        if not quiet then
            for _, look in missing do
                print(`{tag} has no look \`{look}\` in images/{tag}/`)
            end
        end
        table.insert(images, 1, `images/{tag}/base.png`)
        return images
    end
    local name = picture_name(words, earlier, quiet)
    if not name then
        return nil
    end
    local frames = config.frames[name]
    local images = { name = name, sheet = config.sheets[name], frames = frames }
    for _, frame in ipairs(frames or { { name } }) do
        local path = image_path(frame[1])
        if path then
            table.insert(images, path)
        else
            if not quiet then
                print(`no image \`{frame[1]}\` for config.frames["{name}"]`)
            end
            return nil
        end
    end
    return images
end

-- A labelled gray box for images that do not exist yet.
local function placeholder(parent, words, w: number, h: number)
    local box = kulisa.sprite({ parent = parent, width = w, height = h, tint = "#3a3842", opacity = 0.9 })
    kulisa.text({
        parent = box, x = 16, y = 16, text = `\{b}{table.concat(words, " ")}\{/b}`, size = 28,
        font = config.font, wrap = w - 32, color = config.colors.paper,
    })
    return box
end

-- Shows the images of a config.frames entry in a sprite, one after another.
local function play_frames(node, images)
    kulisa.spawn(function()
        repeat
            for i, frame in ipairs(images.frames) do
                local fade = frame.fade or 0
                if fade > 0 and node:exists() then
                    local top = kulisa.sprite({ parent = node, image = images[i], opacity = 0 })
                    top:tween({ opacity = 1 }, { time = fade })
                    kulisa.wait(fade)
                    top:remove()
                end
                if not node:exists() then
                    return
                end
                node.image = images[i]
                kulisa.wait(frame[2] - fade)
            end
        until images.frames.loop == false
    end)
end

-- Scales the picture: a background covers what the window shows (wider screens see more of it),
-- a character has the scale of its tag.
local function fit(entry)
    local node, scale = entry.picture, 1
    if entry.covers then
        local _, _, w, h = moves.area(entry)
        scale = math.max(w / node.width, h / node.height)
        if config.background_scale and node.image then
            -- Its own size, and as much more as the window shows more than the design area.
            scale *= config.background_scale / math.max(W / node.width, H / node.height)
        end
    elseif node.image then
        scale = config.sprite_scale[entry.words[1]] or config.sprite_scale.default or 1
    end
    node.scale = scale
    entry.width, entry.height = node.width * scale, node.height * scale
    moves.put(entry)
end

-- Gives an entry the picture for `words`, if it is not the one there now.
local function dress(entry, words, earlier)
    entry.words = words
    local name = table.concat(words, " ")
    local solid = config.solids[name]
    local images = if solid then nil else find_images(words, earlier)
    local key = if images then images.name or table.concat(images, "\n") else name
    if entry.key == key then
        return
    end
    if entry.picture then
        entry.picture:remove()
    end
    local parent, node = entry.effect, nil
    if images then
        node = kulisa.sprite({ parent = parent, image = images[1] })
        if images.frames then
            play_frames(node, images)
        elseif images.sheet then
            kulisa.frames(node, images.sheet)
        else
            for i = 2, #images do
                kulisa.sprite({ parent = node, image = images[i], z = i })
            end
        end
    elseif solid then
        node = kulisa.sprite({ parent = parent, width = W, height = H, tint = solid })
    elseif entry.background then
        node = placeholder(parent, words, W, H)
    else
        node = placeholder(parent, words, 400, 700)
    end
    entry.key, entry.picture = key, node
    -- So does a color, like `show black`.
    entry.covers = entry.background or solid ~= nil
    fit(entry)
end

local function add(tag: string, behind: boolean)
    local holder = kulisa.group({ parent = if behind then bg_layer else sprite_layer })
    local entry = {
        background = behind, covers = behind,
        holder = holder, effect = kulisa.group({ parent = holder }),
        slide = { x = 0, y = 0 },
    }
    entry.pose = moves.pose(entry)
    if behind then
        background = entry
    else
        order += 1
        holder.z = order
        shown[tag] = entry
    end
    return entry
end

-- The scene's own tag is the background: `show bg night` changes it behind the characters.
local function find(tag: string)
    return if background and background.words[1] == tag then background else shown[tag]
end

-- Ends the changes that one transition is about.
local function settle()
    before = nil
    for _, entry in leaving do
        moves.remove(entry)
    end
    leaving = {}
end

-- Notes where the characters stand, before the first of those changes.
local function remember()
    if before then
        return
    end
    before = {}
    for tag, entry in shown do
        local x, y = moves.feet(entry)
        before[tag] = { x = x, y = y }
    end
end

local function skipping(): boolean
    return state.mode:peek() == "skip" or kulisa.input.down("control")
end

-- Plays the story's `transform` on a shown tag; nil stops it, back where it stands.
function stage.animate(tag: string, name: string?, instant: boolean?)
    local entry = find(tag)
    if not entry then
        print(`animate: \`{tag}\` is not on stage`)
        return
    end
    if entry.anim then
        entry.anim.cancel(true)
        entry.anim = nil
    end
    if name then
        local animation = kulisa.story.transform(name)
        -- One that repeats has no end to jump to.
        instant = (instant or skipping()) and animation.times ~= 0
        entry.anim = kulisa.animate(entry.effect, animation, { instant = instant })
    end
end

-- Shows `words` at a place and plays `steps` from there; without a place or steps, it goes on with
-- what it was doing. `earlier` are the looks from before (the story's `show` gives them).
function stage.show(words, at: string?, earlier, steps)
    remember()
    local entry = find(words[1]) or add(words[1], false)
    dress(entry, words, earlier)
    moves.go(entry, at, steps, skipping())
end

function stage.hide(tag: string)
    remember()
    local entry = find(tag)
    if not entry then
        return
    end
    -- A transition may still take it off the stage.
    entry.holder.visible = false
    table.insert(leaving, entry)
    if entry == background then
        background = nil
    else
        shown[tag] = nil
    end
end

function stage.scene(words, at: string?, steps)
    for tag in shown do
        stage.hide(tag)
    end
    if background then
        stage.hide(background.words[1])
    end
    if words and #words > 0 then
        local entry = add(words[1], true)
        dress(entry, words)
        moves.go(entry, at, steps, skipping())
    end
end

function stage.clear()
    waiting = {}
    stage.scene(nil)
    settle()
end

-- Rebuilds everything after a rollback or load (no transitions).
function stage.restore(s)
    stage.clear()
    local function restore(item, behind: boolean)
        local entry = add(item.image[1], behind)
        dress(entry, item.image, item.earlier)
        moves.go(entry, item.at)
        for name, v in item.pose do
            entry.pose[name] = v
        end
        moves.put(entry)
        -- What repeats starts over, and the rest is where it ended.
        moves.go(entry, nil, item.moves)
        if item.anim then
            stage.animate(item.image[1], item.anim, true)
        end
    end
    if s.background then
        restore(s.background, true)
    end
    for _, item in s.shown do
        restore(item, false)
    end
end

-- The side image of `tag` for the line now showing: a list of images to stack (the first sets
-- the size), or nil when the tag has none (see config.side_images). Its looks are the tag's on
-- stage, or the ones say lines gave it off stage.
function stage.side(tag: string)
    local now = kulisa.story.stage()
    local looks = {}
    for _, item in now.shown or {} do
        if item.image[1] == tag then
            for _, w in item.earlier or {} do
                table.insert(looks, w)
            end
            for i = 2, #item.image do
                table.insert(looks, item.image[i])
            end
        end
    end
    if #looks == 0 and now.looks and now.looks[tag] then
        looks = now.looks[tag]
    end
    if config.side_images[tag] then
        local layers = layer_folders(tag)
        if layers then
            local images = stage.layer_images({ tag, table.unpack(looks) }, layers)
            table.insert(images, 1, `images/{tag}/base.png`)
            return images
        end
    end
    local path = image_path(table.concat({ "side", tag, table.unpack(looks) }, " ")) or image_path(`side {tag}`)
    return path and { path } or nil
end

-- Starts decoding the images the story may show soon (from where it is, or from the start of
-- `label`), so showing them later does not hold up a frame, as Ren'Py predicts images.
function stage.predict(label: string?)
    local ok, upcoming = pcall(kulisa.story.upcoming, { label = label })
    if not ok then
        return
    end
    local paths = {}
    for _, words in upcoming do
        for _, path in ipairs(find_images(words, nil, true) or {}) do
            table.insert(paths, path)
        end
    end
    kulisa.preload(paths)
end

-- Starts the transition called `name` (from config.transitions). Skipping, or turning
-- transitions off in Preferences, makes it instant.
function stage.transition(name: string)
    local t = config.transitions[name]
    if t == nil then
        print(`unknown transition \`{name}\`; add it to config.transitions`)
        return
    end
    local time = if skipping() or not prefs.get("transitions") then 0 else t.time
    if state.transition then
        state.transition:skip()
        state.transition = nil
    end
    if t.move then
        state.transition = moves.slide(t, shown, before or {}, leaving, time)
        leaving = {}
    elseif t.shake then
        state.transition = moves.shake(t, time)
    elseif t.shader then
        state.transition = kulisa.screen:transition({
            shader = t.shader,
            time = time,
            ease = t.ease,
            params = t.params,
            mask = t.mask,
        })
    end
    settle()
    state.busy:set(state.transition ~= nil and not state.transition.done)
end

-- Makes a change the story asked for.
local function change(e)
    if e.with and e.kind ~= "with" then
        -- This transition is only about this change.
        settle()
    end
    if e.kind == "scene" then
        stage.scene(e.image, e.at, e.moves)
    elseif e.kind == "show" then
        stage.show(e.image, e.at, e.earlier, e.moves)
    elseif e.kind == "hide" then
        stage.hide(e.tag)
    elseif e.kind == "animate" then
        stage.animate(e.tag, e.transform)
    end
    if e.with then
        stage.transition(e.with)
    end
end

-- Story stage events. As in Ren'Py, transitions play one after another.
function stage.event(e)
    if e.kind == "scene" then
        -- Window auto: the text box waits for the next line.
        state.window:set(false)
    end
    if state.busy:peek() then
        table.insert(waiting, e)
    else
        change(e)
    end
end

-- Goes on with the changes that waited. After the last transition nothing has to wait: what changes
-- there shows with it.
local function go_on(running: boolean)
    local events, more = waiting, false
    for _, e in events do
        more = more or e.with ~= nil
    end
    if running and more then
        return
    end
    waiting = {}
    -- Each transition starts from the picture before its first change.
    local first = more
    for _, e in events do
        if more and state.busy:peek() then
            table.insert(waiting, e)
        else
            if first or (e.with and e.kind ~= "with") then
                kulisa.screen:freeze()
            end
            change(e)
            first = more and e.with ~= nil
        end
    end
end

kulisa.on("update", function()
    if before then
        settle()
    end
    if not state.busy:peek() then
        return
    end
    local running = not state.transition.done
    if not running then
        state.busy:set(false)
    end
    if #waiting > 0 then
        go_on(running)
    end
    if state.window_after and not state.busy:peek() then
        state.window_after = false
        state.window:set(true)
    end
end)

local function refit()
    if background then
        fit(background)
    end
    for _, entry in shown do
        fit(entry)
    end
end
kulisa.on("resize", refit)
kulisa.on("display", refit)

return stage
