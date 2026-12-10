return {skill_heal = function(caster, target, skill, effect)
    -- KOP-166 and KOP-173. Heals use the table amount for all casters.
    return math.clamp(effect.amount, 0, MAX_U32)
end}
