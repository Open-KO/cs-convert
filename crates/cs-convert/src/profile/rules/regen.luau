return {regen = function(entity, context)
    -- KOP-066 NPCs. The engine schedules the regeneration ticks.
    if entity.kind ~= "player" then
        return {hp = trunc(entity.hp_max / 20), mp = 0}
    end
    -- KOP-066 players. Use the real level ratios and the low-MP priest multiplier.
    local level, hp = entity.level, 0
    local mp = trunc((level * (1 + level / 60) + 1) * 0.2) + 3
    if context.posture == "sitting" then
        hp = trunc(level * (1 + level / 30)) + 3
        mp = trunc(entity.mp_max * 5 / (level + 29)) + 3
    end
    local percent = if (entity.class == 110 or entity.class == 210) and entity.mp * 100 < entity.mp_max * 30 then 120 else 100
    local snow = wars and wars[2]
    if server_zone(entity.zone) == 111 and snow and snow.state == "open" then
        return {hp = 5, mp = 0}
    end
    return {hp = hp, mp = trunc(mp * percent / 100)}
end}
