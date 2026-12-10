return {resurrect_vitals = function(target, caster, skill, effect)
    -- KOP-168. A zero-percent resurrection still returns one HP.
    local loss = target.last_death and target.last_death.experience_loss or 0
    local percent = effect.experience_percent
    -- KOP-168. Split the percentage so the u64 calculation stays exact in the rule number range.
    local experience = trunc(loss / 100) * percent + trunc((loss % 100) * percent / 100)
    return {
        hp=math.max(1, trunc(target.hp_max * effect.hp_percent / 100)),
        mp=trunc(target.mp_max * effect.mp_percent / 100),
        experience=experience,
    }
end}
