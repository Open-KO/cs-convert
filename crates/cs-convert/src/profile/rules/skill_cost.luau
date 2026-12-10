return {skill_cost = function(caster, skill)
    -- KOP-163: mp is the combined skill row's `mp_cost` (MAP-481) for every first type, unscaled by hits;
    -- hp is `hp_cost` only without mp. The engine pays a flying arrow's cost at its flying step.
    local mp = math.clamp(skill.mp_cost or 0, 0, MAX_U32)
    return {mp = mp, hp = if mp == 0 then skill.hp_cost else 0, item = skill.item, item_count = skill.item_count}
end}
