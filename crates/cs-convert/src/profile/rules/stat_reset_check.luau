return {stat_reset_check = function(character)
    -- KOP-193, in the stock order. Levels 1 – 9 are not refused.
    if character.level > 80 then return "level" end
    -- WLD-110's `money` (the carried balance); a view without it skips the check rather than refusing everyone.
    if character.money ~= nil and character.money < stat_reset_price_of(character) then return "not_enough_money" end
    if next(character.equipment or {}) ~= nil then return "equipped" end
    -- The stored allocations equal the race's `ko/stat_reset` row: nothing to reset. Without a row, skip this check.
    local row = lookup("ko/stat_reset", character.race)
    if row then
        local stored, same = character.base_stats or {}, true
        for _, stat in STAT_RESET_STATS do
            if (stored[stat] or 0) ~= row[stat] then same = false end
        end
        if same then return "nothing_to_reset" end
    end
    return "ok"
end}
