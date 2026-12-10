return {hit_chance = function(attacker, target, action, rng)
    -- KOP-063. Players expose their derived values; NPCs expose their template columns.
    local attack = if attacker.kind == "player" then attacker.stats else attacker.template
    local defence = if target.kind == "player" then target.stats else target.template
    local rate = if defence.evasion <= 0 then math.huge else attack.accuracy / defence.evasion
    return hit_grade(rate, rng)
end}
