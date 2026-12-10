return {stat_point_cost = function(character, stat, points)
    -- KOP-067 (ISV-037, Q-1333): a point costs one point, but a stored stat never passes 255; past it the cost
    -- is the largest u32, which no free pool reaches, so the request is refused `not_allowed`.
    local stats = character.base_stats or character.stats
    local current = stats[stat] or 0
    if current + points <= 255 then
        return points
    end
    return 4294967295
end}
