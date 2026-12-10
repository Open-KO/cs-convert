return {attack_result = function(attacker, target, action, grade, hp_lost)
    -- KOP-069 (Q-1128): the strike report of 51k §3.10. A player striking an NPC always reports a hit, a miss
    -- grade included (its damage is 0); other strikes report a miss when no hit points were lost.
    -- Never `critical` or `block`.
    if attacker.kind == "player" and target.kind ~= "player" then
        return "hit"
    end
    if hp_lost == 0 then
        return "miss"
    end
    return "hit"
end}
