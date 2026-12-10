return {skill_hit = function(caster, target, skill, effect, rng)
    -- KOP-164 and KOP-165. Harmful spell rolls are in skill_damage.
    if effect.kind ~= "strike" or effect.hit_mode == "always" then return "normal" end
    local percent = effect.hit_percent or 100
    if effect.hit_mode == "absolute" then
        return if rand(rng, 0, 100) < percent then "normal" else "miss"
    end
    local attack, defence = caster.stats or caster.template, target.stats or target.template
    local evasion = defence.evasion or 0
    local rate = if evasion <= 0 then math.huge else (attack.accuracy or 0) / evasion * percent / 100
    return hit_grade(rate, rng)
end}
