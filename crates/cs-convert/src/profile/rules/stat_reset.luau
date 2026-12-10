return {stat_reset = function(character)
    -- KOP-193: the race's `ko/stat_reset` allocations, else the five stored ones; the free points by level.
    local level = character.level
    local row, stored, stats = lookup("ko/stat_reset", character.race), character.base_stats or {}, {}
    for _, stat in STAT_RESET_STATS do
        stats[stat] = if row then row[stat] else (stored[stat] or 0)
    end
    return {base_stats = stats, free_points = (level - 1) * 3 + 10 + 2 * math.max(0, level - 60)}
end}
