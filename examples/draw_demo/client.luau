--!strict
-- /drawdemo: a small HUD at the top of the screen and a sign pinned where
-- you stand. /drawdemo again takes them away. /drawdemo where prints where
-- the sign is on the screen.

local sign: { x: number, y: number, z: number }? = nil
local shown = false
local started = 0

local function shapes(): { any }
	local list: { any } = {
		{ kind = "rect", x = 0.5, y = 0.06, w = 360, h = 54, round = 8, colour = "#101018d0" },
		{ kind = "rect", x = 0.5, y = 0.06, dx = -176, w = 4, h = 38, round = 2, colour = "#ff4fa0" },
		{ kind = "text", x = 0.5, y = 0.06, dy = -9, text = "Draw demo", size = 20 },
		{
			kind = "text",
			x = 0.5,
			y = 0.06,
			dy = 13,
			text = string.format("%.0f s since /drawdemo", now() - started),
			size = 13,
			colour = "#ffffffa0",
		},
		{ kind = "circle", x = 0.5, y = 0.5, r = 3, colour = "#ffffff80" },
		{ kind = "circle", x = 0.5, y = 0.5, r = 12, fill = false, width = 1.5, colour = "#ffffff60" },
	}
	local at = sign
	if at then
		local top = { x = at.x, y = at.y, z = at.z + 2.5 }
		table.insert(list, { kind = "line", at = at, to = top, width = 3, colour = "#ff4fa0", size_at = 10 })
		table.insert(list, { kind = "rect", at = top, w = 240, h = 80, round = 10, colour = "#101018d0", size_at = 10 })
		table.insert(list, { kind = "rect", at = top, w = 240, h = 80, round = 10, fill = false, width = 2, colour = "#ff4fa0", size_at = 10 })
		table.insert(list, { kind = "text", at = top, dy = -14, text = "You were here", size = 26, size_at = 10 })
		table.insert(list, { kind = "text", at = top, dy = 18, text = me() and me().name or "", size = 16, colour = "#ff4fa0", size_at = 10 })
	end
	return list
end

local timer: number? = nil

local function stop()
	if timer then
		clear_timer(timer)
		timer = nil
	end
	shown = false
	sign = nil
	draw.set(nil)
end

register_command("drawdemo", function(_, args)
	if args[1] == "where" then
		local at = sign
		if not at then
			return ui.notify("No sign: /drawdemo first", 3000)
		end
		local sx, sy = draw.to_screen(at.x, at.y, at.z + 2.5)
		return ui.notify(sx and string.format("sign at %.2f, %.2f", sx, sy :: number) or "sign is not on the screen", 3000)
	end
	if shown then
		return stop()
	end
	local self = me()
	local p = self and player(self.id)
	sign = if p and p.pos then { x = p.pos.x, y = p.pos.y, z = p.pos.z } else nil
	started = now()
	shown = true
	if not draw.set(shapes()) then
		stop()
		return ui.notify("sixm draws no overlay here (no-egui.txt?)", 4000)
	end
	timer = set_interval(1000, function()
		draw.set(shapes())
	end)
	if not sign then
		ui.notify("Your position isn't known yet: HUD only", 3000)
	end
end, { help = "Draw demo: a HUD and a sign where you stand", usage = "/drawdemo [where]", complete = { { "where" } } })

on("resource_stopping", stop)
