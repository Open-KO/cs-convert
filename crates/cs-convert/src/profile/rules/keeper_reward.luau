return {keeper_reward = function(war, objective, top_damager, party)
    -- KOP-228 (51s §2.6, MAP-633): the objective id is 100 × server zone + the spawn's special type.
    local awards = {}
    local kind = objective.id % 100
    local coins, points
    if kind >= 90 and kind <= 93 then
        coins, points = 300000, 1000
    elseif kind == 98 or kind == 99 then
        coins, points = 500000, 2000
    else
        return awards
    end
    -- The connected top damager; none in 320, 330 or 640. War 3 halves the base points.
    if not top_damager then return awards end
    local zone = top_damager.zone
    if zone == 320 or zone == 330 or zone == 640 then return awards end
    if war.id == 3 then points = trunc(points / 2) end
    if not party then
        table.insert(awards, {player = top_damager.character_id, coins = coins, points = points})
        return awards
    end
    -- The party's connected places share by level, without a range, zone or life check; an empty sum pays nothing.
    local levels = 0
    for _, member in party.members do
        if member.online then levels += member.level end
    end
    if levels <= 0 then return awards end
    for _, member in party.members do
        if member.online then
            table.insert(awards, {
                player = member.id,
                coins = trunc(coins * member.level / levels),
                points = trunc(points * member.level / levels),
            })
        end
    end
    return awards
end}
