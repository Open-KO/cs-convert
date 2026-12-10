return {skill_over_time = function(caster, target, skill, effect, rng)
    -- KOP-166. Split the scaled total across two-second ticks.
    local ticks = math.clamp(trunc(effect.duration / 2), 1, 10000)
    local total = effect.total
    -- KOP-166: a negative total takes the negative of KOP-164's loss, drawn once per target at application.
    if total < 0 then total = -spell_loss(caster, target, effect, total, true, rng) end
    return {ticks=ticks, tick=math.clamp(trunc(total / ticks), -2147483648, 2147483647), interval=2}
end}
