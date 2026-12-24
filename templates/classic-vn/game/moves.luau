-- Where things stand on the stage and how they move: places (`at left`), the steps below a `show`
-- or `scene`, and the transitions that slide or shake.
--
-- What is on stage is an entry (made in game/stage.luau). Its `pose` says where it stands and how
-- it looks there, in the words of the story: `pos_x` and `pos_y` are the point of the screen it
-- stands on, `anchor_x` and `anchor_y` the point of the picture that is there (all as shares: 0 is
-- the left or top edge, 1 the right or bottom one), and `x`, `y`, `rotation`, `scale_x`, `scale_y`
-- and `opacity` change it from there. Steps move these numbers, and `moves.put` follows them.

local config = require("game/config")
local tilt = require("game/tilt")

local moves = {}

local W, H = config.display.width, config.display.height

-- The point of the screen and of the picture that a place in the config stands for.
local function place(entry, name: string?)
    local places = if entry.background then config.background_positions else config.positions
    local default = if entry.background then "center" else config.default_position
    local at = places[name or default]
    if at == nil and name then
        print(`unknown position \`{name}\`; using {default}`)
        at = places[default]
    end
    if type(at) ~= "table" then
        at = { pos_x = at }
    end
    -- Characters stand on the bottom edge, backgrounds are centered.
    local y = if entry.background then 0.5 else 1
    return {
        pos_x = at.pos_x or at.align_x or 0.5,
        pos_y = at.pos_y or at.align_y or y,
        anchor_x = at.anchor_x or at.align_x or 0.5,
        anchor_y = at.anchor_y or at.align_y or y,
    }
end

-- How something new stands on the stage.
function moves.pose(entry)
    local pose = place(entry)
    pose.x, pose.y, pose.rotation = 0, 0, 0
    pose.scale_x, pose.scale_y, pose.opacity = 1, 1, 1
    return pose
end

-- The area that places are shares of: the design area, or all that has to be covered.
function moves.area(entry): (number, number, number, number)
    if not entry.covers then
        return 0, 0, W, H
    end
    -- Room to move for tilt parallax, so the edges never show.
    local x, y, w, h = kulisa.screen:visible()
    local m = tilt.margin()
    return x - m, y - m, w + 2 * m, h + 2 * m
end

-- How much farther out something is moved where the window shows more than the design area (by
-- `room`): all of it for what is quite outside of that area, nothing for what is half inside.
local function beyond(share: number, room: number): number
    return math.clamp(share * 2 - 1, 0, 1) * math.max(room, 0)
end

-- Where the anchor of a picture is with this pose.
local function spot(entry, pose): (number, number)
    local ax, ay, aw, ah = moves.area(entry)
    local x, y = ax + aw * pose.pos_x + pose.x, ay + ah * pose.pos_y + pose.y
    if not entry.covers then
        local w = math.max(entry.width * math.abs(pose.scale_x), 1)
        local h = math.max(entry.height * math.abs(pose.scale_y), 1)
        local left, top = x - w * pose.anchor_x, y - h * pose.anchor_y
        local vx, vy, vw, vh = kulisa.screen:visible()
        local m = tilt.margin(1)
        x += beyond((left + w - W) / w, vx + vw - W + m) - beyond(-left / w, m - vx)
        y += beyond((top + h - H) / h, vy + vh - H + m) - beyond(-top / h, m - vy)
    end
    return x, y
end

-- Puts the nodes of an entry where its pose says.
function moves.put(entry)
    if entry.gone then
        return
    end
    local pose, holder = entry.pose, entry.holder
    local x, y = spot(entry, pose)
    holder.x, holder.y = x + entry.slide.x, y + entry.slide.y
    holder.rotation, holder.opacity = pose.rotation, pose.opacity
    holder.scale_x, holder.scale_y = pose.scale_x, pose.scale_y
    -- The anchor is where the holder is, so the picture turns and grows around it.
    entry.picture.x, entry.picture.y = -entry.width * pose.anchor_x, -entry.height * pose.anchor_y
end

-- Sends an entry to a place, and plays steps from there (`moves` of the story's events). They end
-- what it was doing, but the values they do not name go on to where they were going.
function moves.go(entry, at: string?, steps, instant: boolean?)
    local function animate(animation, instant)
        entry.moving = kulisa.animate(entry.pose, animation, {
            instant = instant,
            place = function(name)
                return place(entry, name)
            end,
            on_move = function()
                moves.put(entry)
            end,
        })
    end
    if at then
        animate({ steps = { { props = { at = at }, time = 0 } } }, true)
    end
    if steps then
        -- Steps that repeat have no end to jump to.
        animate(steps, instant and steps.times ~= 0)
    end
end

-- Takes an entry off the stage.
function moves.remove(entry)
    entry.gone = true
    if entry.moving then
        entry.moving.cancel()
    end
    if entry.anim then
        entry.anim.cancel()
    end
    entry.holder:remove()
end

-- Transitions ----------------------------------------------------------------------------

-- Runs `finish` after `time` seconds, or when the player skips it (a handle like the one of
-- `kulisa.screen:transition`).
local function transition(time: number, finish)
    local handle = { done = false }
    function handle.skip()
        if not handle.done then
            handle.done = true
            finish()
        end
    end
    if time > 0 then
        kulisa.after(time, handle.skip)
    else
        handle.skip()
    end
    return handle
end

-- The middle of a picture's bottom edge with this pose.
local function feet(entry, pose): (number, number)
    local x, y = spot(entry, pose)
    x += entry.width * pose.scale_x * (0.5 - pose.anchor_x)
    y += entry.height * pose.scale_y * (1 - pose.anchor_y)
    return x, y
end

-- Where that is now, on the way through a transition too.
function moves.feet(entry): (number, number)
    local x, y = feet(entry, entry.pose)
    return x + entry.slide.x, y + entry.slide.y
end

-- Slides characters to where they stand now from where they stood `before` ({ x, y } by tag). New
-- ones come from `t.enter`, and the ones `leaving` go to `t.leave` (both like a place).
function moves.slide(t, shown, before, leaving, time: number)
    local slides, gone = {}, {}
    -- From one offset to another, in pixels.
    local function slide(entry, x: number, y: number, to_x: number, to_y: number)
        if x == to_x and y == to_y then
            return
        end
        entry.slide.x, entry.slide.y = x, y
        local animation = { steps = { { props = { x = to_x, y = to_y }, time = time, ease = t.ease } } }
        local running = kulisa.animate(entry.slide, animation, {
            on_move = function()
                moves.put(entry)
            end,
        })
        table.insert(slides, { entry = entry, running = running, x = to_x, y = to_y })
    end
    -- How far it is from where an entry stands to a side of the stage.
    local function away(entry, side): (number, number)
        local pose = table.clone(entry.pose)
        for name, v in side do
            pose[name] = v
        end
        local x, y = feet(entry, pose)
        local here_x, here_y = feet(entry, entry.pose)
        return x - here_x, y - here_y
    end
    for tag, entry in shown do
        local old = before[tag]
        if old then
            local x, y = feet(entry, entry.pose)
            slide(entry, old.x - x, old.y - y, 0, 0)
        elseif t.enter then
            local x, y = away(entry, t.enter)
            slide(entry, x, y, 0, 0)
        end
    end
    for _, entry in leaving do
        if t.leave and not entry.background and not shown[entry.words[1]] then
            entry.holder.visible = true
            slide(entry, 0, 0, away(entry, t.leave))
            table.insert(gone, entry)
        else
            moves.remove(entry)
        end
    end
    return transition(time, function()
        for _, s in slides do
            s.running.cancel()
            s.entry.slide.x, s.entry.slide.y = s.x, s.y
            moves.put(s.entry)
        end
        for _, entry in gone do
            moves.remove(entry)
        end
    end)
end

-- Shakes the picture back and forth by `t.shake` ({ x, y } in pixels).
function moves.shake(t, time: number)
    local camera = kulisa.camera
    local wave = { side = 1 }
    local steps = { { props = { side = -1 }, time = 0.1 }, { props = { side = 1 }, time = 0.1 } }
    local running = kulisa.animate(wave, { steps = steps, times = 0 }, {
        on_move = function()
            camera.shake_x, camera.shake_y = t.shake[1] * wave.side, t.shake[2] * wave.side
        end,
    })
    return transition(time, function()
        running.cancel()
        camera.shake_x, camera.shake_y = 0, 0
    end)
end

return moves
