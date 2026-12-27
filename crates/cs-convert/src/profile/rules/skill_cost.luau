-- KOP-163 (Q-2375): a status skill aimed at one target pays its mana when the status takes hold (stock Moral 1, 2, 3,
-- 5, 7, 8 and 14, MAP-485); a cast on the caster's party, around the caster or on the ground pays at its fire.
local ONE_TARGET = {[1] = true, [2] = true, [3] = true, [5] = true, [7] = true, [8] = true, [14] = true}
local STATUS_TYPE = 4

-- Whether the skill's only type is 4 (a status) and it is aimed at one target, by its client main row.
local function status_on_one(id)
    local main = lookup("ko/skill_magic_main", id)
    return main ~= nil
        and main.first_detail_type == STATUS_TYPE
        and (main.second_detail_type or 0) == 0
        and ONE_TARGET[main.target_kind or 0] == true
end

return {skill_cost = function(caster, skill)
    -- KOP-163: mp is the combined skill row's `mp_cost` (MAP-481) for every first type, unscaled by hits;
    -- hp is `hp_cost` only without mp. The engine pays a flying arrow's cost at its flying step.
    local mp = math.clamp(skill.mp_cost or 0, 0, MAX_U32)
    return {
        mp = mp,
        hp = if mp == 0 then skill.hp_cost else 0,
        item = skill.item,
        item_count = skill.item_count,
        on_effect = status_on_one(skill.id),
    }
end}
