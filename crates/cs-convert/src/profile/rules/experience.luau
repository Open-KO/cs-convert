local function experience_exempt(player)
    local zone = server_zone(player.zone)
    return zone == 30 or (zone >= 40 and zone <= 45)
        or zone == 48 or zone == 111 or (zone == 53 and player.level > 40)
end

return {experience = function(victim, total_damage, damage_list, parties)
    local awards = {}
    if total_damage <= 0 then return awards end
    local experience, level = victim.template.experience, victim.level
    local party_by_id, party_damage = {}, {}
    for _, party in parties or {} do party_by_id[party.id] = party end
    local function share(damage)
        return math.ceil(experience * damage / total_damage)
    end
    -- KOP-067 solo shares and party damage aggregation.
    for _, entry in damage_list do
        local player = entry.player
        if not player or player.zone ~= victim.zone or entry.damage <= 0
            or not entry.distance or trunc(entry.distance) > 50 then continue end
        if entry.party and party_by_id[entry.party] then
            party_damage[entry.party] = (party_damage[entry.party] or 0) + entry.damage
        elseif player.hp ~= 0 and not experience_exempt(player) then
            local delta = level - player.level
            local factor = if delta <= -14 then 0.2 elseif delta <= -8 then 0.5 elseif delta <= -2 then 0.8 else 1
            table.insert(awards, {player = entry.id, amount = math.ceil(share(entry.damage) * factor)})
        end
    end
    -- KOP-067 and KOP-194. Count every member for the level bonus, then award in-range members.
    for _, party in parties or {} do
        local damage = party_damage[party.id]
        if not damage or #party.members == 0 then continue end
        local count, levels = #party.members, 0
        for _, member in party.members do levels += member.level end
        if levels <= 0 then continue end
        local delta = level - trunc(levels / count)
        local factor = if delta >= 8 then 2 elseif delta >= 5 then 1.5 elseif delta >= 2 then 1.2 else 1
        local pool = math.ceil(share(damage) * factor) * (1 + 0.3 * (count - 1))
        -- KOP-194 excludes dead members from awards but counts them above.
        for _, member in party.members do
            if member.online and member.alive and member.same_zone and member.distance and member.distance <= 50 and member.entity
                and not experience_exempt(member.entity) then
                table.insert(awards, {player = member.id, amount = math.ceil(pool * member.level / levels)})
            end
        end
    end
    return awards
end}
