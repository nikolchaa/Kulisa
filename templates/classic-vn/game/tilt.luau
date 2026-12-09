-- Tilt parallax: tilting a phone or tablet moves the camera a little, and backgrounds move
-- less than characters, so the scene gains depth, like a window. Players switch it off in
-- Preferences ("Tilt parallax"); `config.tilt` tunes it. Devices without motion sensors
-- (desktops) never move.
--
-- The screen's frame comes from gravity, not from the sensor axes: a phone held sideways for a
-- landscape game reads its tilt in its upright frame, so the axis gravity pulls along most
-- picks which way is down (snapped to 90 degrees, as the system does when it rotates the
-- screen). The neutral pose follows the player's hands slowly, so how the device is held does
-- not matter, only how it moves.

local config = require("game/config")
local prefs = require("game/prefs")

local tilt = {}

-- The screen's down direction in the device frame (x, y), snapped to an axis.
local down_x, down_y = 0, -1
local base_roll, base_pitch = nil, nil
local off_x, off_y = 0, 0 -- smoothed camera offset, game pixels
local applied_x, applied_y = 0, 0 -- the part of the camera position this module set
local background = nil -- the layer of backgrounds (game/stage.luau)

-- The background layer: it follows the camera by `config.tilt.background` while tilting is on
-- (and fully otherwise, so camera shakes and zooms move it as before).
function tilt.attach(layer)
    background = layer
end

-- Whether the device can tilt the scene at all.
function tilt.available(): boolean
    return kulisa.sensors.available()
end

-- Whether tilting moves the scene now.
function tilt.on(): boolean
    return tilt.available() and prefs.get("tilt_parallax") == true
end

-- How far backgrounds may move, in game pixels: a background covers this much more than the
-- screen on each side, so its edges never show.
function tilt.margin(): number
    if not tilt.available() then
        return 0
    end
    return math.ceil(config.tilt.pixels * config.tilt.background)
end

-- Turns it on or off. Call it from a tap or click: browsers on iOS ask for permission then.
function tilt.set(on: boolean)
    prefs.set("tilt_parallax", on)
    if tilt.available() then
        kulisa.sensors.enable(on)
    end
    base_roll, base_pitch = nil, nil
end

local function snap(gx: number, gy: number)
    -- Keep the current down unless another axis is clearly stronger (no flicker at 45 degrees).
    local here = gx * down_x + gy * down_y
    local best_x, best_y, best = down_x, down_y, here
    for _, d in { { 1, 0 }, { -1, 0 }, { 0, 1 }, { 0, -1 } } do
        local v = gx * d[1] + gy * d[2]
        if v > best then
            best_x, best_y, best = d[1], d[2], v
        end
    end
    if best > here + 2.5 then
        down_x, down_y = best_x, best_y
        base_roll, base_pitch = nil, nil
    end
end

-- The camera offset the device's pose asks for, in game pixels (0, 0 without readings).
local function target(dt: number, on: boolean): (number, number)
    if not on then
        return 0, 0
    end
    local gx, gy, gz = kulisa.sensors.gravity()
    if gx == nil then
        return 0, 0
    end
    snap(gx, gy)
    -- The screen's right, in the device frame: down turned a quarter.
    local right_x, right_y = -down_y, down_x
    local along = gx * down_x + gy * down_y
    -- Leaning: right edge down is positive. Pitch: the top leaning away is positive.
    local roll = math.atan2(gx * right_x + gy * right_y, along)
    local pitch = math.atan2(-gz, along)
    if base_roll == nil then
        base_roll, base_pitch = roll, pitch
    end
    -- The neutral pose follows the hands, so only movement counts.
    local follow = math.min(1, dt * config.tilt.recenter)
    base_roll += (roll - base_roll) * follow
    base_pitch += (pitch - base_pitch) * follow
    local range = math.rad(config.tilt.degrees)
    local px = math.clamp((roll - base_roll) / range, -1, 1)
    local py = math.clamp((pitch - base_pitch) / range, -1, 1)
    return px * config.tilt.pixels, -py * config.tilt.pixels
end

function tilt.update(dt: number)
    local on = tilt.on()
    -- Off and at rest (always on desktops): nothing to move.
    if not on and off_x == 0 and off_y == 0 and applied_x == 0 and applied_y == 0 then
        if background and background.parallax ~= 1 then
            background.parallax = 1
        end
        return
    end
    local tx, ty = target(dt, on)
    local ease = math.min(1, dt * 8)
    off_x += (tx - off_x) * ease
    off_y += (ty - off_y) * ease
    if math.abs(off_x) < 0.01 and math.abs(off_y) < 0.01 and tx == 0 and ty == 0 then
        off_x, off_y = 0, 0
    end
    -- Only this module's share of the camera changes, so story camera moves still work.
    local cam = kulisa.camera
    cam.x += off_x - applied_x
    cam.y += off_y - applied_y
    applied_x, applied_y = off_x, off_y
    if background then
        background.parallax = if on then config.tilt.background else 1
    end
end

-- The offset in use (tests and debugging).
function tilt.offset(): (number, number)
    return off_x, off_y
end

-- Start reading the sensors if the preference is on (native apps need no tap for that).
function tilt.start()
    if tilt.on() then
        kulisa.sensors.enable(true)
    end
    kulisa.on("update", tilt.update)
end

return tilt
