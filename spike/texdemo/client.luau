-- texdemo: /texdemo on|near|off|signs. This player's view only.
local SIGN = "sign:sweet_taylor_farms"

local function say(text)
	ui.notify("texdemo: " .. text, 6000)
end

register_command("texdemo", function(_src, args)
	local what = args[1] or "on"
	if what == "on" then
		local n, why = texture.replace(SIGN, "eren.bmp.b64")
		say(n and (n .. " texture(s) repainted (near and far)") or ("failed: " .. tostring(why)))
	elseif what == "near" then
		local n, why = texture.replace({ near = texture.signs().sweet_taylor_farms.near }, "eren.bmp.b64")
		say(n and (n .. " texture(s) repainted (near only)") or ("failed: " .. tostring(why)))
	elseif what == "off" then
		local n, why = texture.clear()
		say(n and (n .. " texture(s) given back") or ("failed: " .. tostring(why)))
	elseif what == "signs" then
		for name, s in pairs(texture.signs()) do
			say(name .. ": near " .. s.near .. ", far " .. tostring(s.far))
		end
	else
		say("usage: /texdemo on|near|off|signs")
	end
end, { help = "Put a picture on the Sweet Taylor Farms sign (test)", usage = "on|near|off|signs" })
