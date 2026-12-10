return {status_values = function(caster, target, skill, effect)
    -- KOP-167. MAP-493 selects the export duration before constructing the effect.
    local mods = effect.mods or {}
    -- Buff type 10 on a player: the instance keeps int(base cha x (ko_magic_attack - 100) / 100) as a
    -- `ko_spell_cha` gain until it ends or is replaced.
    if effect.status == 10 and target.kind == "player" then
        local base = (target.base_stats or {}).cha or 0
        local gain = trunc(base * ((effect.ko_magic_attack or 100) - 100) / 100)
        mods = table.clone(mods)
        table.insert(mods, {value = "ko_spell_cha", add = gain, percent = 100})
    end
    return {duration = effect.duration, mods = mods}
end}
