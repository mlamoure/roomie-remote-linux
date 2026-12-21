-- Roomie announces its layout through its title. Only Hyprland changes Wayland geometry.
local previous = {}
local app = "io.github.mlamoure.RoomieLinux"

local function layout(w)
  if not w or w.class ~= app or not w.mapped then return end
  local id = w.address
  local saved = previous[id]
  local target = "address:" .. id
  local function resize(width, height)
    hl.dispatch(hl.dsp.window.resize({ window = target, x = width, y = height, relative = false }))
  end

  if w.title == "Roomie — Mini" and not saved then
    if (w.fullscreen or 0) ~= 0 then return end
    previous[id] = {
      floating = w.floating, width = w.size.x, height = w.size.y, x = w.at.x, y = w.at.y,
    }
    if not w.floating then
      hl.dispatch(hl.dsp.window.float({ window = target, action = "on" }))
    end
    resize(380, 208)
    hl.dispatch(hl.dsp.window.center({ window = target }))
  elseif w.title == "Roomie" and saved then
    previous[id] = nil
    if not saved.floating then
      hl.dispatch(hl.dsp.window.float({ window = target, action = "off" }))
    else
      if not w.floating then
        hl.dispatch(hl.dsp.window.float({ window = target, action = "on" }))
      end
      resize(saved.width, saved.height)
      hl.dispatch(hl.dsp.window.move({ window = target, x = saved.x, y = saved.y, relative = false }))
    end
  end
end

hl.on("window.title", layout)
hl.on("window.close", function(w)
  if w and w.address then previous[w.address] = nil end
end)
