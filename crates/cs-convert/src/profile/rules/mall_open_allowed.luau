return {mall_open_allowed = function(character)
    -- KOP-284: the converted stock zones 40 – 45 (CS 400 – 450, MAP-144) refuse; the client shows the
    -- `unavailable` and `no_space` box texts itself (MAP-791).
    local zone = character.zone
    if zone >= 400 and zone <= 450 and zone % 10 == 0 then
        return {code = "unavailable"}
    end
    -- No empty bag place refuses, even for a stackable offer.
    if character.bag_free ~= nil and character.bag_free == 0 then
        return {code = "no_space"}
    end
    return {code = "ok"}
end}
