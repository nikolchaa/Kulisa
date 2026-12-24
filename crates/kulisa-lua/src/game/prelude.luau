-- Kulisa Luau prelude: coroutine scheduling. Runs before the sandbox is enabled, so it can
-- still add fields to the `kulisa` table.

-- Only there in development runs: they tell about options and widget properties that do nothing.
local check, check_widget = kulisa._check, kulisa._check_widget

local tasks = {}

local function resume(co, ...)
    local ok, err = coroutine.resume(co, ...)
    if not ok then
        err = debug.traceback(co, tostring(err))
        kulisa._report(err)
    end
    return ok, err
end

-- Runs `f(...)` as a task that may `kulisa.wait` and `kulisa.await`. Returns whether its
-- first step succeeded, and the error (with a traceback) if not.
function kulisa.spawn(f, ...)
    local co = coroutine.create(f)
    local ok, err = resume(co, ...)
    if ok and coroutine.status(co) ~= "dead" then
        table.insert(tasks, co)
    end
    return ok, if ok then nil else err
end

-- Waits `secs` seconds (0 = until the next frame). Only inside a task.
function kulisa.wait(secs)
    local until_ = kulisa.now() + (secs or 0)
    repeat
        coroutine.yield()
    until kulisa.now() >= until_
end

-- Waits until `handle.done` (tweens) or `fn()` returns true. Only inside a task.
function kulisa.await(handle)
    if type(handle) == "function" then
        while not handle() do
            coroutine.yield()
        end
    else
        while not handle.done do
            coroutine.yield()
        end
    end
end

-- Timers: run `f` once after `secs` (kulisa.after) or every `secs` (kulisa.every). The handle
-- has `cancel()` and `done` (true once cancelled, or after an `after` fired), so tasks can
-- `kulisa.await` it. Callbacks run once per frame at most; time is game time.
local timers = {}

local function timer(secs, f, repeating)
    if type(secs) ~= "number" or secs < 0 then
        error("the delay must be a number of seconds, 0 or more", 3)
    end
    if type(f) ~= "function" then
        error("the second argument must be a function", 3)
    end
    local t = { due = kulisa.now() + secs, secs = secs, f = f, repeating = repeating }
    local handle = { done = false }
    function handle.cancel()
        handle.done = true
    end
    t.handle = handle
    table.insert(timers, t)
    return handle
end

-- Plays a video over everything, fitted to the window with black around it. A click, tap, key or
-- gamepad button skips it unless `skippable = false`, and the game gets no input meanwhile. Takes
-- the options of `kulisa.video.play`. `on_done` runs once it is over; the handle has `done`, `video`
-- and `skip()`.
local cutscene = nil
local on_event = kulisa.on
local INPUT = {
    press = true, release = true, move = true, key = true, key_up = true, wheel = true, tap = true,
    long_press = true, swipe = true, pinch = true, rotate = true, pad_press = true, pad_release = true,
    pad_axis = true, text = true, preedit = true,
}

function kulisa.on(event, f)
    if INPUT[event] and type(f) == "function" then
        local inner = f
        f = function(...)
            if not cutscene then
                inner(...)
            end
        end
    end
    return on_event(event, f)
end

function kulisa.video.cutscene(path, opts)
    opts = opts or {}
    if check then
        check("kulisa.video.cutscene", opts, { "loop", "paused", "volume", "channel", "skippable", "on_done" })
    end
    local ui = kulisa.ui
    if cutscene then
        cutscene.skip()
    end
    local video = kulisa.video.play(path, {
        loop = opts.loop, paused = opts.paused, volume = opts.volume, channel = opts.channel,
    })
    local layer = kulisa.layer({ parallax = 0, z = 2 ^ 30 })
    local back = kulisa.sprite({ parent = layer, tint = "#000000" })
    local picture = kulisa.sprite({ parent = layer, image = video.image, visible = false })
    local handle = { done = false, video = video }
    local listeners = {}
    cutscene = handle

    local function finish()
        if handle.done then
            return
        end
        handle.done = true
        cutscene = nil
        for _, id in listeners do
            kulisa.off(id)
        end
        ui.hide("_cutscene")
        layer:remove()
        video:stop()
        if opts.on_done then
            opts.on_done()
        end
    end
    handle.skip = finish

    -- A modal screen keeps the pointer from what is below it.
    local skippable = opts.skippable ~= false
    ui.screen("_cutscene", function()
        return ui.box({ width = "fill", height = "fill", on_press = if skippable then finish else nil })
    end, { z = 2 ^ 30, modal = true, nav = false, area = "screen" })
    ui.show("_cutscene")

    table.insert(listeners, on_event("update", function()
        if video.done then
            return finish()
        end
        local x, y, w, h = kulisa.screen:visible()
        back.x, back.y, back.width, back.height = x, y, w, h
        if video.ready and video.width > 0 then
            local scale = math.min(w / video.width, h / video.height)
            picture.width, picture.height = video.width * scale, video.height * scale
            picture.x = x + (w - picture.width) / 2
            picture.y = y + (h - picture.height) / 2
            picture.visible = true
        end
    end))
    if skippable then
        table.insert(listeners, on_event("key", finish))
        table.insert(listeners, on_event("pad_press", finish))
    end
    return handle
end

-- Whether a cutscene is playing.
function kulisa.video.in_cutscene()
    return cutscene ~= nil
end

-- What moves a node for `kulisa.animate`: `x`, `y` and `rotation` are offsets from where it is,
-- `scale` multiplies, the others are the values to reach.
local function node_mover(node)
    local base = {
        x = node.x, y = node.y, rotation = node.rotation, opacity = node.opacity,
        scale_x = node.scale_x, scale_y = node.scale_y,
    }
    local tweens = {}
    local mover = {}
    function mover.alive()
        return node:exists()
    end
    function mover.last_round()
        return false
    end
    -- Starts a movement of `time` seconds.
    function mover.start(props, time, ease)
        if next(props) == nil then
            return
        end
        local to = {}
        for k, v in props do
            if k == "x" or k == "y" or k == "rotation" then
                to[k] = base[k] + v
            elseif k == "scale" then
                to.scale_x, to.scale_y = base.scale_x * v, base.scale_y * v
            elseif k == "scale_x" or k == "scale_y" then
                to[k] = base[k] * v
            else
                to[k] = v
            end
        end
        if time > 0 then
            table.insert(tweens, node:tween(to, { time = time, ease = ease }))
        else
            for k, v in to do
                node[k] = v
            end
        end
    end
    function mover.step()
        for i = #tweens, 1, -1 do
            if tweens[i].done then
                table.remove(tweens, i)
            end
        end
    end
    function mover.cancel(reset)
        for _, tween in tweens do
            tween:cancel()
        end
        if reset and node:exists() then
            for k, v in base do
                node[k] = v
            end
        end
    end
    return mover
end

-- The animations of each table: how many there were, and the latest one that moves each value.
local animated = setmetatable({}, { __mode = "k" })

-- What moves the numbers of a table for `kulisa.animate`. An animation takes the values it names
-- from older ones, which go on with their others.
local function table_mover(values, on_move)
    local all = animated[values] or { count = 0, owner = {} }
    animated[values] = all
    all.count += 1
    local me = all.count
    local base, running = {}, {}
    local mover = {}
    function mover.alive()
        return true
    end
    -- A newer animation ends a loop after the round it plays.
    function mover.last_round()
        return all.count > me
    end
    function mover.start(props, time, ease)
        local from = {}
        for name in props do
            if (all.owner[name] or 0) <= me then
                all.owner[name] = me
                from[name] = values[name]
                base[name] = base[name] or values[name]
            end
        end
        table.insert(running, { from = from, to = props, began = kulisa.now(), time = time, ease = ease })
    end
    function mover.step()
        local moved = false
        for i = #running, 1, -1 do
            local m = running[i]
            local t = kulisa.now() - m.began
            local k = if t < m.time then kulisa.ease(m.ease, t / m.time) else nil
            for name, from in m.from do
                if all.owner[name] == me then
                    values[name] = if k then from + (m.to[name] - from) * k else m.to[name]
                    moved = true
                end
            end
            if not k then
                table.remove(running, i)
            end
        end
        if moved and on_move then
            on_move()
        end
    end
    function mover.cancel(reset)
        if reset then
            for name, v in base do
                if all.owner[name] == me then
                    values[name] = v
                end
            end
            if on_move then
                on_move()
            end
        end
    end
    return mover
end

-- Plays an animation: a story `transform` by name, or { steps, times }. A step is { props, time,
-- ease }, or a list of those to play at the same time. It moves a node from where it is, or the
-- numbers of a table to the values given (see the movers above). For a table, `opts.place(name)`
-- returns the values that `at` stands for, and `opts.on_move()` runs when values have changed.
-- `opts.instant` jumps to the end (a loop just stays put). The handle has `done` and
-- `cancel(reset)`, where `reset` puts everything back.
function kulisa.animate(target, t, opts)
    if type(t) == "string" then
        t = kulisa.story.transform(t)
    end
    opts = opts or {}
    local is_node = type(target) == "userdata"
    -- Checked here, so a mistake names the game's line and not one of these.
    if not is_node and type(target) ~= "table" or type(t) ~= "table" or type(t.steps) ~= "table" then
        error("kulisa.animate needs a node (or a table of numbers) and an animation with `steps`, like { steps = { { props = { x = 100 }, time = 0.5 } } }", 2)
    end
    -- The values a part of a step goes to, and what is wrong with it.
    local function read(part)
        if type(part) ~= "table" or type(part.props) ~= "table" or type(part.time) ~= "number" then
            return nil, "it needs `props` (a table) and `time` (in seconds)"
        end
        local props = part.props
        if is_node then
            return props, kulisa._check_tween(props, part)
        end
        if props.at ~= nil then
            if not opts.place then
                return nil, "`at` needs the option `place`, a function that returns the values of a place"
            end
            local place = opts.place(props.at)
            if type(place) ~= "table" then
                return nil, `there is no place \`{props.at}\``
            end
            -- The other values count on top of the place.
            props = table.clone(place)
            for name, v in part.props do
                if name ~= "at" then
                    props[name] = v
                end
            end
        end
        for name, v in props do
            if type(target[name]) ~= "number" then
                return nil, `the table has no number \`{name}\``
            elseif type(v) ~= "number" then
                return nil, `\`{name}\` must be a number`
            end
        end
        return props, kulisa._check_tween({}, part)
    end
    local steps = {}
    for i, step in t.steps do
        local parts = {}
        local list = if type(step) == "table" and type(step[1]) == "table" then step else { step }
        for _, part in list do
            local props, wrong = read(part)
            if wrong then
                error(`step {i} of the animation: {wrong}`, 2)
            end
            if check then
                check(`step {i} of the animation`, part, { "props", "time", "ease" })
            end
            table.insert(parts, { props = props, time = part.time, ease = part.ease })
        end
        table.insert(steps, parts)
    end
    if check then
        check("the animation", t, { "steps", "times" })
        check("kulisa.animate", opts, if is_node then { "instant" } else { "instant", "place", "on_move" })
    end
    local times = t.times or 1
    local mover = if is_node then node_mover(target) else table_mover(target, opts.on_move)
    local handle = { done = false }
    function handle.cancel(reset)
        handle.done = true
        mover.cancel(reset)
    end
    if opts.instant then
        if times > 0 then
            for _, parts in steps do
                for _, part in parts do
                    mover.start(part.props, 0)
                end
                mover.step()
            end
        end
        handle.done = true
        return handle
    end
    -- Waits for the next frame. Whether there is still something to do then.
    local function frame()
        coroutine.yield()
        handle.done = handle.done or not mover.alive()
        return not handle.done
    end
    kulisa.spawn(function()
        local played = 0
        -- When the step should begin: frames come a little later, and that must not add up.
        local due = kulisa.now()
        while true do
            local waited = false
            for _, parts in steps do
                local last = 0
                for _, part in parts do
                    mover.start(part.props, math.max(due + part.time - kulisa.now(), 0), part.ease)
                    last = math.max(last, part.time)
                end
                mover.step()
                due += last
                while kulisa.now() < due do
                    waited = true
                    if not frame() then
                        return
                    end
                    mover.step()
                end
            end
            played += 1
            if played == times or mover.last_round() then
                break
            end
            -- A loop with no time in it must still give the frame back.
            if not waited then
                if not frame() then
                    return
                end
                due = kulisa.now()
            end
        end
        handle.done = true
    end)
    return handle
end

-- Shows a sprite sheet: the node's image as `cols` x `rows` frames, numbered from 1 across then
-- down. `fps` plays them (`from`, `to`, `loop = false` to stop at the end). The handle has
-- `frame`, `done`, `show(n)` and `stop()`.
function kulisa.frames(node, opts)
    if check then
        check("kulisa.frames", opts, { "cols", "rows", "from", "to", "fps", "loop" })
    end
    local cols, rows = opts.cols or 1, opts.rows or 1
    local first, last = opts.from or 1, opts.to or cols * rows
    node.width, node.height = node.width / cols, node.height / rows
    local handle = { frame = first, done = false }
    function handle.show(n)
        local i = n - 1
        local c, r = i % cols, i // cols
        node.uv = { c / cols, r / rows, (c + 1) / cols, (r + 1) / rows }
        handle.frame = n
    end
    function handle.stop()
        handle.done = true
    end
    handle.show(first)
    if opts.fps and opts.fps > 0 then
        kulisa.spawn(function()
            local n = first
            while not handle.done and node:exists() do
                kulisa.wait(1 / opts.fps)
                if handle.done or not node:exists() then
                    return
                end
                n += 1
                if n > last then
                    if opts.loop == false then
                        break
                    end
                    n = first
                end
                handle.show(n)
            end
            handle.done = true
        end)
    else
        handle.done = true
    end
    return handle
end

function kulisa.after(secs, f)
    return timer(secs, f, false)
end

function kulisa.every(secs, f)
    return timer(math.max(secs, 0.001), f, true)
end

local function run_timers()
    local now = kulisa.now()
    local i = 1
    while i <= #timers do
        local t = timers[i]
        if not t.handle.done and now >= t.due then
            if t.repeating then
                repeat t.due += t.secs until t.due > now
            else
                t.handle.done = true
            end
            -- tostring: errors from engine calls are not strings, which debug.traceback refuses.
            local ok, err = xpcall(t.f, function(e) return debug.traceback(tostring(e)) end)
            if not ok then
                kulisa._report(tostring(err))
            end
        end
        if t.handle.done then
            table.remove(timers, i)
        else
            i += 1
        end
    end
end

-- Called by the engine once per frame.
function kulisa._tick(dt)
    local i = 1
    while i <= #tasks do
        local co = tasks[i]
        if coroutine.status(co) == "suspended" then
            resume(co)
        end
        if coroutine.status(co) == "dead" then
            table.remove(tasks, i)
        else
            i += 1
        end
    end
    run_timers()
end

-- UI widget constructors: plain tables tagged with their kind. Children go in the list part.
do
    local ui = kulisa.ui
    local function kind(k)
        return function(t)
            t = t or {}
            if check_widget then
                check_widget(k, t)
            end
            t._kind = k
            return t
        end
    end
    for _, k in { "box", "row", "column", "grid", "image", "button", "slider", "scroll", "node" } do
        ui[k] = kind(k)
    end
    -- ui.text("Hello", { size = 30 }) or ui.text{ text = "Hello", size = 30 }
    function ui.text(t, opts)
        if type(t) ~= "table" then
            opts = opts or {}
            opts.text = t
            t = opts
        end
        if check_widget then
            check_widget("text", t)
        end
        t._kind = "text"
        return t
    end
    -- Empty space that takes what is left in a row or column.
    function ui.spacer(t)
        t = t or {}
        if check_widget then
            check_widget("spacer", t)
        end
        t._kind = "box"
        t.width = t.width or "fill"
        t.height = t.height or "fill"
        return t
    end
end

-- Text fields: ui.input{ id, value = signal, placeholder, max_length, password, on_change,
-- on_submit, ...button and text look properties }. Clicking (or Enter / A on) a field edits
-- it: typing inserts at the caret, Backspace / Delete / arrows / Home / End edit, Enter
-- submits, Escape stops. `value` is a signal that always holds the text. Built on
-- kulisa.input.start_text and the `text` / `key` events, so games can write their own.
do
    local ui = kulisa.ui
    local active -- { id, value, opts } for the field being edited
    local caret = 0 -- insert position, in characters
    local composing = "" -- what an input method has not finished yet, shown at the caret
    local active_id = ui.signal(nil)
    local blink = ui.signal(true)
    local revision = ui.signal(0)
    local blinker

    local function chars(s: string): number
        return utf8.len(s) or #s
    end

    -- The byte offset after `n` characters.
    local function offset(s: string, n: number): number
        if n <= 0 then
            return 0
        end
        return (utf8.offset(s, n + 1) or #s + 1) - 1
    end

    local function touch()
        revision:set(revision:peek() + 1)
        blink:set(true)
    end

    local function stop()
        if active then
            active = nil
            composing = ""
            active_id:set(nil)
            if blinker then
                blinker.cancel()
                blinker = nil
            end
            kulisa.input.stop_text()
        end
    end

    local function start(id: string, value, opts)
        stop()
        active = { id = id, value = value, opts = opts }
        caret = chars(value:peek() or "")
        active_id:set(id)
        kulisa.input.start_text({ id = id })
        blinker = kulisa.every(0.5, function()
            blink:set(not blink:peek())
        end)
        touch()
    end

    local function replace(text: string)
        active.value:set(text)
        if active.opts.on_change then
            active.opts.on_change(text)
        end
        touch()
    end

    -- Text entry ended from outside (the field's screen was hidden, or a script called
    -- stop_text): the field stops editing too.
    kulisa.on("update", function()
        if active and not kulisa.input.text_active() then
            stop()
        end
    end)

    kulisa.on("text", function(s: string)
        if not active then
            return
        end
        composing = ""
        local text = active.value:peek() or ""
        local max = active.opts.max_length
        if max and chars(text) + chars(s) > max then
            s = s:sub(1, offset(s, max - chars(text)))
            if s == "" then
                return touch()
            end
        end
        local at = offset(text, caret)
        caret += chars(s)
        replace(text:sub(1, at) .. s .. text:sub(at + 1))
    end)

    kulisa.on("preedit", function(s: string)
        if active then
            composing = s
            touch()
        end
    end)

    kulisa.on("key", function(key: string)
        if not active then
            return
        end
        local text = active.value:peek() or ""
        if key == "backspace" and caret > 0 then
            local from, to = offset(text, caret - 1), offset(text, caret)
            caret -= 1
            replace(text:sub(1, from) .. text:sub(to + 1))
        elseif key == "delete" and caret < chars(text) then
            local from, to = offset(text, caret), offset(text, caret + 1)
            replace(text:sub(1, from) .. text:sub(to + 1))
        elseif key == "left" then
            caret = math.max(caret - 1, 0)
            touch()
        elseif key == "right" then
            caret = math.min(caret + 1, chars(text))
            touch()
        elseif key == "home" then
            caret = 0
            touch()
        elseif key == "end" then
            caret = chars(text)
            touch()
        elseif key == "enter" or key == "escape" then
            local submit = active.opts.on_submit
            -- Stop after this frame's handlers, so the game's own Enter / Escape handlers
            -- still see that a field was being edited.
            local field = active
            kulisa.after(0, function()
                if active == field then
                    stop()
                end
            end)
            if key == "enter" and submit then
                submit(text)
            end
        end
    end)

    local function escape(s: string): string
        return (s:gsub("{", "{{"):gsub("}", "}}"))
    end

    local CONTROL = { value = true, placeholder = true, max_length = true, password = true, on_change = true,
        on_submit = true, placeholder_color = true, size = true, font = true, color = true, align = true , edit = true }

    -- Value signals whose field already started editing by itself (`edit = true`).
    local autostarted = setmetatable({}, { __mode = "k" })

    function ui.input(opts)
        opts = opts or {}
        local id = opts.id
        if type(id) ~= "string" then
            error("ui.input needs an `id` string, so it can tell which field is being edited", 2)
        end
        local value = opts.value
        if type(value) ~= "table" and type(value) ~= "userdata" then
            error("ui.input needs `value = signal`", 2)
        end
        if check_widget then
            check_widget("input", opts)
        end
        local text = value() or ""
        local editing = active_id() == id
        -- `edit = true`: start editing as soon as the field shows, once per value signal.
        if opts.edit and not editing and not autostarted[value] then
            autostarted[value] = true
            kulisa.after(0, function()
                start(id, value, opts)
            end)
        end
        revision() -- rebuild on caret moves
        local function plain(s: string): string
            return escape(if opts.password then string.rep("*", chars(s)) else s)
        end
        local shown
        if editing then
            local at = offset(text, caret)
            local new = if composing == "" then "" else "{color=#8a8a96}" .. plain(composing) .. "{/color}"
            local mark = if blink() then "|" else " "
            shown = plain(text:sub(1, at)) .. new .. mark .. plain(text:sub(at + 1))
        else
            shown = if text == "" then escape(opts.placeholder or "") else plain(text)
        end
        local field = {
            _kind = "button",
            id = id,
            on_click = function()
                start(id, value, opts)
            end,
            selected = editing,
        }
        for k, v in opts do
            if not CONTROL[k] then
                field[k] = v
            end
        end
        local dim = text == "" and not editing
        table.insert(field, ui.text{
            text = shown,
            size = opts.size,
            font = opts.font,
            align = opts.align,
            width = "fill",
            color = if dim then opts.placeholder_color or "#8a8a96" else opts.color,
        })
        return field
    end
end
