return {skill_flight_speed = function(caster, skill, power)
    -- MAP-646 (51o §8.19): the catapult's attack throws at power × 0.1 + 8 m/s. Only a siege engine's power bar
    -- sends `power` (WKC-109); every other cast keeps the skill's `flight_speed` column.
    if power ~= nil then
        return power * 0.1 + 8
    end
    return skill.flight_speed
end}
