return {level_rewards = function(character, new_level)
    -- KOP-067. The stat budget includes both assigned stats and free points.
    local stats = character.base_stats or character.stats
    local total = stats.str + stats.sta + stats.dex + stats.int + stats.cha + (stats.free_stat_points or 0)
    local limit = 297 + 3 * new_level + 2 * math.max(0, new_level - 60)
    local stat_points = if total >= limit then 0 elseif new_level <= 60 then 3 else 5

    -- KOP-067. Count both free and spent skill points.
    local total_skill_points = stats.free_skill_points or 0
    for _, points in character.skill_pages or {} do total_skill_points += points end
    local skill_points = if new_level > 9 and total_skill_points < 2 * (new_level - 9) then 2 else 0
    return {stat_points = stat_points, skill_points = skill_points}
end}
