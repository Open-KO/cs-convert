-- Divide before multiplying so the scaled loss is exact throughout ARCH-050's integer range.
local function fraction(value, numerator, denominator)
    local remainder = value % denominator
    return (value - remainder) / denominator * numerator + trunc(remainder * numerator / denominator)
end

local function base_loss(victim, killer, cause)
    -- KOP-068. No loss below level six, without a killer or in a current war zone.
    if victim.level < 6 or not killer then return 0 end
    local zone = server_zone(victim.zone)
    -- KOP-061 selects server zone 101 for the supplied national war, even when closed.
    if zone == 101 or zone == 30 or (zone >= 40 and zone <= 45)
        or zone == 48 or zone == 111 or (zone == 53 and victim.level > 40) then return 0 end

    -- KOP-068 and MAP-259. The levels table is keyed by contiguous levels starting at one.
    local levels = tables["levels"]
    if not levels then return 0 end
    local row = levels:get(math.min(victim.level, levels:count()))
    if not row then return 0 end
    local experience = row.experience
    if cause == "other" then return 0 end
    if killer.kind ~= "player" then
        -- KOP-068 NPC kills. Patrol guards and enemy castles use the reduced loss.
        local kind = killer.template.type
        local enemy_home = (zone == 1 or zone == 2) and zone ~= victim.nation
        if cause == "skill" and enemy_home then return trunc(experience / 100) end
        if kind == 14 or kind == 30 then return 0 end
        if enemy_home or (cause ~= "skill" and kind == 11) then return trunc(experience / 100) end
        return trunc(experience / 20)
    end

    if zone <= 3 or zone == 32 or zone == 33 or zone == 54 or is_frontier(victim.zone) then return 0 end
    if killer.nation == victim.nation then return fraction(experience, 3, 100) end
    if zone == 31 then return fraction(experience, 5, 1000) end
    return trunc(experience / 100)
end

return {death_penalty = function(victim, killer, cause)
    local loss = base_loss(victim, killer, cause)
    -- KOP-361 (51k §3.13): with `ko.premium` `accounts`, a victim with premium recovers half the base loss, rounded
    -- down, before the rest is charged.
    if PREMIUM == 2 and (victim.premium or 0) ~= 0 then
        return loss - trunc(loss / 2)
    end
    return loss
end}
