-- KOP-227: zone 640 (CS full id) while war 2 is open (`wars[2].state`, false for a missing row).
local function snow_war_open()
    local snow = wars and wars[2]
    return snow ~= nil and snow.state == "open"
end
