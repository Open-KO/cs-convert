-- KOP-061. Live NPC combat values override template columns when supplied.
local function npc_value(npc, name)
    local live = npc.stats[name]
    if live ~= nil then return live end
    return npc.template[name] or 0
end

-- KOP-065. Master passives apply only to HP damage.
local function master_loss(player, amount)
    local class = (player.class or 0) % 100
    local points = (player.skill_pages or {})["8"] or 0
    if points <= 80 and (class == 6 or class == 8 or class == 10 or class == 12) then
        if player.level >= 70 and points >= 10 then return trunc(amount * 85 / 100) end
        if player.level >= 65 and points >= 5 then return trunc(amount * 90 / 100) end
    end
    return amount
end

local elemental_resist = {"res_fire", "res_cold", "res_lightning", "res_poison"}
local group_defence = {[1]="def_dagger", [2]="def_sword", [3]="def_axe", [4]="def_mace", [5]="def_spear", [7]="def_bow"}

-- KOP-065 and KOP-165: hand elements, drains, mirror and weapon-group defences, then the PvP divisor. A weapon
-- skill (`skill`) stops after the divisor: KOP-165 adds no battle bonus.
local function basic_elements(attacker, target, player_target, hit, rng, result, skill)
    local stats = attacker.stats
    local hands = {{stats.elem_r_kind, stats.elem_r_amount}, {stats.elem_l_kind, stats.elem_l_amount}}
    for index, hand_effect in hands do
        local kind, amount = hand_effect[1] or 0, hand_effect[2] or 0
        local resistance = elemental_resist[kind]
        if resistance then
            if player_target then
                local resist = math.min(target.stats[resistance] or 0, 200)
                local elemental = trunc(amount * 230 / math.max(1, resist + 250))
                hit += trunc(trunc(0.85 * elemental + 0.3 * rand(rng, 0, elemental)) * (1 + attacker.level / 60))
            else
                local resist = npc_value(target, resistance)
                if index == 2 then resist = math.min(resist, 200) end
                hit += amount - trunc(amount * resist / 200)
            end
        elseif kind == 6 and not player_target then
            result.mp += trunc(hit * amount / 100)
        elseif player_target and kind == 5 then
            result.attacker_hp += trunc(trunc(hit * amount / 100) / 3)
        elseif player_target and kind == 7 then
            result.attacker_mp += trunc(trunc(hit * amount / 100) / 3)
        end
    end
    if not player_target then
        for _, hand_effect in hands do
            if hand_effect[1] == 5 then result.attacker_hp += trunc(hit * 5 / 100) end
            if hand_effect[1] == 7 then result.attacker_mp += trunc(hit * 7 / 100) end
        end
        return hit
    end

    if target.stats.elem_l_kind == 8 then
        local reflected = trunc(trunc(hit / 3) * (target.stats.elem_l_amount or 0) / 100)
        result.attacker_hp_loss = master_loss(attacker, math.clamp(reflected, 0, 1000000000))
    end
    local equipment = attacker.equipment or {}
    for _, slot in {SLOT_RIGHT_HAND, SLOT_LEFT_HAND} do
        local column = group_defence[weapon_group(world_item_row(world_hand(equipment, slot)))]
        if column then hit -= trunc(hit * (target.stats[column] or 0) / 200) end
    end
    hit = trunc(hit / 3)
    if not skill and server_zone(attacker.zone) == 101 then
        local bonus = lookup("ko/constants", "battle.damage_bonus." .. tostring(attacker.nation))
        hit = trunc(hit * (1 + 0.1 * (bonus and bonus.value or 0)))
    end
    return hit
end
