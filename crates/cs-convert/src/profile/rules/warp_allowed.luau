return {warp_allowed = function(character, warp)
    -- KOP-069. WAR-020 handles battlefield entry.
    if is_frontier(warp.to_zone) then
        local national = wars and wars[1]
        if national and national.state == "open" then return {kind = "not_allowed"} end
        local snow = wars and wars[2]
        if character.level < 30 and not (snow and snow.state == "open") then
            return {kind = "level", args = {"30"}}
        end
        if character.points == 0 then return {kind = "points"} end
    end
    local zone = server_zone(warp.to_zone)
    if (zone == 11 or zone == 12) and character.level < 40 then
        return {kind = "level", args = {"40"}}
    end
    return {kind = "ok"}
end}
