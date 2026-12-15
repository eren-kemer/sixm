-- texdemo: /texdemo on|pair|near|list|off|signs. This player's view only.
local SIGN = "sign:sweet_taylor_farms"

local function say(text)
	ui.notify("texdemo: " .. text, 6000)
end

local function report(n, why, what)
	say(n and (n .. " texture(s) repainted (" .. what .. ")") or ("failed: " .. tostring(why)))
end

register_command("texdemo", function(_src, args)
	local what = args[1] or "on"
	local farm = texture.signs().sweet_taylor_farms
	if what == "on" then
		-- A named sign: near and far, the same picture.
		local n, why = texture.replace(SIGN, "test.bmp.b64")
		report(n, why, "sign, same picture near and far")
	elseif what == "pair" then
		-- A named sign with a picture each: the TEST picture close up, "FAR" from afar.
		local n, why = texture.replace(SIGN, { near = "test.bmp.b64", far = "far.bmp.b64" })
		report(n, why, "sign, own picture for the far model")
	elseif what == "near" then
		-- A {near=, far=} pair with only near.
		local n, why = texture.replace({ near = farm.near }, "test.bmp.b64")
		report(n, why, "near only")
	elseif what == "list" then
		-- A plain list of ids.
		local ids = { farm.near }
		if type(farm.far) == "table" then
			for _, id in ipairs(farm.far) do
				table.insert(ids, id)
			end
		elseif farm.far then
			table.insert(ids, farm.far)
		end
		local n, why = texture.replace(ids, "far.bmp.b64")
		report(n, why, "list of ids, FAR on both")
	elseif what == "off" then
		local n, why = texture.clear()
		say(n and (n .. " texture(s) given back") or ("failed: " .. tostring(why)))
	elseif what == "signs" then
		for name, s in pairs(texture.signs()) do
			local far = type(s.far) == "table" and table.concat(s.far, ", ") or tostring(s.far)
			say(name .. ": near " .. s.near .. ", far " .. far)
		end
	else
		say("usage: /texdemo on|pair|near|list|off|signs")
	end
end, { help = "Put a picture on the Sweet Taylor Farms sign (test)", usage = "on|pair|near|list|off|signs" })
