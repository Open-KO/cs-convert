return {respawn_redirect = function(character)
    local zone = server_zone(character.zone)
    local frontier = is_frontier(character.zone)
    if ((frontier or zone == 31) and character.level < 30)
        or (frontier and character.points == 0) then
        return character.nation * 10
    end
    if ((zone == 11 or zone == 12) and character.level < 40)
        or (zone >= 60 and zone <= 69 and character.level < 60)
        or zone == 55 then
        return 210
    end
    return nil
end}
