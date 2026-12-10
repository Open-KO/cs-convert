return {npc_action = function(npc, target, rng)
    -- KOP-069, KOP-173 and SKS-082. Absent skills leave the normal strike.
    local template = npc.template
    if template.special_skill and template.special_skill ~= 0
        and rand(rng, 1, 10000) <= (template.special_chance or 0) then
        return {kind = "skill", skill = template.special_skill, area = template.special_area or false,
            extra_delay = template.special_delay or 0}
    end
    return {kind = "strike"}
end}
