return {respawn_vitals = function(character)
    local zone = server_zone(character.zone)
    local protected = not is_frontier(character.zone) and (zone < 100 or zone >= 200)
    return {
        hp = character.hp_max,
        mp = character.mp,
        protect_seconds = if protected then 15 else 0,
    }
end}
