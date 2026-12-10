local resistances = {"res_fire", "res_cold", "res_lightning", "res_magic", "res_curse", "res_poison"}
local warriors = {[101]=true, [105]=true, [106]=true, [201]=true, [205]=true, [206]=true}

-- KOP-061: an NPC's live combat value overrides its template column (FMS-050 resistances included).
local function npc_stat(npc, name)
    local live = npc.stats and npc.stats[name]
    if live ~= nil then return live end
    return (npc.template or {})[name] or 0
end

-- KOP-161: R for spell element e; 0 for e = 0 except a player's common resistance (KOP-164, Q-668).
local function spell_resistance(target, element)
    local name = resistances[element]
    if target.kind == "player" then
        return target.stats[name or "res_all"] or 0
    end
    return if name then npc_stat(target, name) else 0
end

local function spell_loss(caster, target, effect, amount, overtime, rng)
    local player = caster.kind == "player"
    -- KOP-164: an NPC caster's harmful spell on an NPC causes no loss, before the flat and scaled cases.
    if not player and target.kind ~= "player" then return 0 end
    -- Only over-time totals and initial HP amounts without `ko_flat` scale; otherwise the loss is |v|.
    if not overtime and (effect.stat == "mp" or effect.ko_flat) then return -amount end
    local element = effect.element or 0
    local resistance = spell_resistance(target, element)
    local staff, power, affinity = nil, 0, 0
    local charisma = 0
    if player then
        -- KOP-161: base charisma is `base_stats.cha`; a staff is a group-11 right hand with an empty left hand.
        -- WLD-110 keys equipment by slot name, which `world_hand` maps through `equipment_slots`.
        local stats, equipment = caster.stats, caster.equipment or {}
        charisma = (caster.base_stats or {}).cha or 0
        local right = world_hand(equipment, SLOT_RIGHT_HAND)
        local row = item_row(right)
        if element ~= 4 and not world_hand(equipment, SLOT_LEFT_HAND) and weapon_group(row) == 11 then
            staff, power = right, row.damage or 0
            if stats.elem_r_kind == element and (target.kind ~= "player" or (element >= 1 and element <= 3)) then
                affinity = power
            end
        end
    end
    if target.kind == "player" then
        -- KOP-164 on a player: an NPC caster grades first; a player caster scales by base charisma.
        local hit, bonus = amount, 0
        if player then
            hit = trunc(amount * charisma / 186)
            bonus = math.max(0, charisma - 86) + (caster.stats.ko_spell_cha or 0)
        else
            local evasion = target.stats.evasion or 0
            local rate = if evasion <= 0 then math.huge else npc_stat(caster, "accuracy") / evasion
            if hit_grade(rate, rng) == "miss" then return 0 end
        end
        if warriors[target.class] then resistance = trunc(resistance * 14 / 10) end
        local m = trunc(hit * 230 / math.max(1, resistance + 250))
        local roll = rand(rng, m, 0)
        local damage = trunc(f32(trunc(f32(f32(0.85) * m)) + f32(f32(0.3) * roll))) - bonus
        if staff then
            if staff.durability == 0 then power, affinity = trunc(power / 3), trunc(affinity / 3) end
            local level = caster.level
            damage = trunc(f32(f32(damage - f32(f32(f32(0.8) * power) + trunc(power * level / 60)))
                - f32(f32(f32(0.8) * affinity) + trunc(affinity * level / 30))))
        end
        return math.max(0, -trunc(damage / 3))
    end
    -- KOP-164 on an NPC: total charisma adds the worn `cha_b` and the held type-10 gain.
    local total = charisma + ((caster.base_values or {}).cha_equipment or 0) + (caster.stats.ko_spell_cha or 0)
    local m = math.abs(trunc(amount * (total + 20) / 170))
    local d1 = trunc(m - 0.7 * m * resistance / 200)
    local roll = rand(rng, 0, math.max(0, d1))
    local bonus = 0
    if staff then
        bonus = trunc(0.8 * power + power * caster.level / 60)
        if affinity > 0 then bonus += trunc(0.8 * affinity + affinity * caster.level / 30) end
    end
    return math.max(0, trunc(trunc(0.7 * (m - 0.9 * m * resistance / 200)) + 0.2 * roll + bonus))
end
