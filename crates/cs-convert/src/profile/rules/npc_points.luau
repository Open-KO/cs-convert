local MAX_I32 = 2147483647

return {npc_points = function(victim, total_damage, damage_list, parties)
    -- KOP-224 (51k §3.11, MAP-644): `experience`'s shares with the NPC's `loyalty` in place of its experience, the
    -- solo level-difference factors, and the party rule with 0.2 in place of 0.3; i32 values, no 16-bit wrap.
    local awards = {}
    local loyalty = victim.template.loyalty or 0
    if total_damage <= 0 or loyalty == 0 then return awards end
    local level = victim.level
    local party_by_id, party_damage = {}, {}
    for _, party in parties or {} do party_by_id[party.id] = party end
    local function share(damage)
        return math.ceil(loyalty * damage / total_damage)
    end
    local function award(player, amount)
        table.insert(awards, {player = player, amount = math.clamp(amount, -MAX_I32 - 1, MAX_I32)})
    end
    for _, entry in damage_list do
        local player = entry.player
        if not player or player.zone ~= victim.zone or entry.damage <= 0
            or not entry.distance or trunc(entry.distance) > 50 then continue end
        if entry.party and party_by_id[entry.party] then
            party_damage[entry.party] = (party_damage[entry.party] or 0) + entry.damage
        elseif player.hp ~= 0 then
            local delta = level - player.level
            local factor = if delta <= -14 then 0.2 elseif delta <= -8 then 0.5 elseif delta <= -2 then 0.8 else 1
            award(entry.id, math.ceil(share(entry.damage) * factor))
        end
    end
    for _, party in parties or {} do
        local damage = party_damage[party.id]
        if not damage or #party.members == 0 then continue end
        local count, levels = #party.members, 0
        for _, member in party.members do levels += member.level end
        if levels <= 0 then continue end
        local delta = level - trunc(levels / count)
        local factor = if delta >= 8 then 2 elseif delta >= 5 then 1.5 elseif delta >= 2 then 1.2 else 1
        local pool = math.ceil(share(damage) * factor) * (1 + 0.2 * (count - 1))
        for _, member in party.members do
            if member.online and member.alive and member.same_zone and member.distance and member.distance <= 50 then
                award(member.id, math.ceil(pool * member.level / levels))
            end
        end
    end
    return awards
end}
