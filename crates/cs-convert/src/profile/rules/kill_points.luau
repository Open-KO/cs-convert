-- KOP-223: the victim's death tile is in `ko/double_point_tiles` (MAP-257), by its zone's MAP-262 cell size (Q-848).
local function double_tile(victim)
    local row = lookup("ko/server_zone", victim.zone)
    local size, position = row and row.cell_size, victim.position
    if not size or size <= 0 or not position then return false end
    local tx = trunc((position.x or position[1]) / size)
    local tz = trunc(-(position.z or position[3]) / size)
    if tx < 0 or tz < 0 then return false end
    local tiles = tables["ko/double_point_tiles"]
    return tiles ~= nil and tiles:get(victim.zone, tx, tz) ~= nil
end

return {kill_points = function(context)
    -- KOP-223 (51r §1.9, 51s §2.5). Zones are CS full ids; `zone` is the victim's. No level difference.
    local killer, victim, zone, war, party = context.killer, context.victim, context.zone, context.war, context.party
    local awards = {}
    if zone == 640 and snow_war_open() then return awards end
    if killer.nation == victim.nation and zone ~= 300 then return awards end
    -- Points are never negative after WAR-042, so "0 points" is any balance not above 0.
    local balance = victim.points or 0
    if balance <= 0 then return awards end
    if zone == 480 or killer.zone == 480 or killer.zone == 310 then return awards end
    local excluded = zone == 320 or zone == 330 or (zone >= 400 and zone <= 450)
    if party then
        -- A party also excludes a killer in 540, while a victim in 210 is not excluded.
        if excluded or killer.zone == 540 then return awards end
    elseif excluded or zone == 210 then
        return awards
    end
    local siege = zone == 300 and war ~= nil and war.id == 4
    -- In 300 outside a siege a solo kill gives nothing; the party rule uses the ordinary row.
    if zone == 300 and not siege and not party then return awards end
    local gain, loss
    if siege then
        gain, loss = 0, 50
    elseif zone == 10 or zone == 20 or server_zone(zone) == 201 then
        gain, loss = 50, 50
    elseif war ~= nil and war.id == 3 and war.state == "open" then
        gain, loss = 30, 15
    else
        gain, loss = 50, 25
    end
    -- Outside a siege a party kill takes a positive balance below the loss, and the base gain is twice it.
    if party and not siege and balance < loss then
        gain, loss = 2 * balance, balance
    end
    if double_tile(victim) then gain *= 2 end
    if party then
        -- Each of the n living connected members, anywhere, gets floor(floor((14n + 86) × gain ÷ 100) ÷ n).
        local members = {}
        for _, member in party.members do
            if member.online and member.alive then table.insert(members, member) end
        end
        local n = #members
        if n == 0 then return awards end
        local each = trunc(trunc((14 * n + 86) * gain / 100) / n)
        if each ~= 0 then
            for _, member in members do table.insert(awards, {player = member.id, amount = each}) end
        end
    elseif gain ~= 0 then
        table.insert(awards, {player = killer.character_id, amount = gain})
    end
    table.insert(awards, {player = victim.character_id, amount = -loss})
    return awards
end}
