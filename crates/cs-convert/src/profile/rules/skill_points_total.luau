return {skill_points_total = function(character)
    -- KOP-171. Each level past level nine grants two points, within the u16 pool.
    return math.clamp(2 * (character.level - 9), 0, 65535)
end}
