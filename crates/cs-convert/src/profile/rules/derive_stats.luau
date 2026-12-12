local factor_columns = {[1]="short_sword", [2]="sword", [3]="axe", [4]="club", [5]="spear",
    [7]="bow", [8]="bow", [10]="bow", [11]="staff"}
local totals = {
    ac="item_defence", hit_rate="hit_rate", evasion_rate="evasion_rate",
    str_b="str_b", sta_b="sta_b", dex_b="dex_b", int_b="int_b", cha_b="cha_b",
    max_hp_b="max_hp_b", max_mp_b="max_mp_b",
    dagger_ac="def_dagger", sword_ac="def_sword", mace_ac="def_mace",
    axe_ac="def_axe", spear_ac="def_spear", bow_ac="def_bow",
    fire_r="res_fire", cold_r="res_cold", lightning_r="res_lightning",
    magic_r="res_magic", poison_r="res_poison", curse_r="res_curse",
}
local elements = {"fire_damage", "ice_damage", "lightning_damage", "poison_damage",
    "hp_drain", "mp_damage", "mp_drain", "mirror_damage"}
local dex_classes = {[102]=true, [107]=true, [108]=true}
local warrior_classes = {[101]=true, [105]=true, [106]=true}

local function element(row, broken)
    local kind, amount = 0, 0
    if row and not broken then
        for index, column in elements do
            local value = row[column] or 0
            if value ~= 0 then kind, amount = index, value end
        end
    end
    return kind, amount
end

-- KOP-062 step 8 (Q-1561, 51i §4.9): MAP-322's base `attack_interval` (s) × MAP-323's `interval_percent` ÷ 100.
local function client_cadence(item)
    if item == nil then return 1 end
    local number = item.id
    local base = lookup("items", number - number % VARIANT_DIVISOR)
    local variant_set = base and base.variant_set
    local variant = variant_set and lookup("item_variants", variant_set * VARIANT_DIVISOR + number % VARIANT_DIVISOR)
    if not variant then return 1 end
    return (base.attack_interval or 0) * (variant.interval_percent or 100) / 100
end

local function derive_stats(character)
    local class, level, stats = character.class, character.level, character.stats
    local coefficient = assert(lookup("ko/coefficient", class), "missing class coefficient")
    local code = class % 100 + 100
    local equipment = character.equipment
    local stored = character.base_stats or stats

    -- KOP-062 steps 1 and 6. Broken items retain their maximum-vital bonuses.
    local sum = {}
    for _, name in totals do sum[name] = 0 end
    sum.hit_rate, sum.evasion_rate = 100, 100
    for _, item in equipment do
        local row = world_item_row(item)
        if row then
            for column, name in totals do
                if item.durability ~= 0 or column == "max_hp_b" or column == "max_mp_b" then
                    sum[name] += row[column] or 0
                end
            end
        end
    end

    -- KOP-062 step 2. Add equipment to the base stats.
    local str = stats.str or 0
    local sta = stats.sta or 0
    local int = stats.int or 0
    local dex = stats.dex or 0
    local S, D, T, I = str + sum.str_b, dex + sum.dex_b, sta + sum.sta_b, int + sum.int_b

    -- KOP-062 step 3. Select the weapon factor and bow.
    local right, left = world_hand(equipment, SLOT_RIGHT_HAND), world_hand(equipment, SLOT_LEFT_HAND)
    local right_row, left_row = world_item_row(right), world_item_row(left)
    local g, left_group = weapon_group(right_row), weapon_group(left_row)
    local column, left_column = factor_columns[g], factor_columns[left_group]
    local factor = if column then coefficient[column] or 0 else 0
    local bow_held_left = factor == 0 and left_column == "bow"
    local delay_item = if bow_held_left then left else right
    local delay_row = if bow_held_left then left_row else right_row

    -- KOP-062 step 4. Item hit counts a durability-0 item at a tenth; the dexterity-mode W reads each hand's
    -- full damage and is reduced after the formula instead (Q-1132).
    local right_damage, left_damage = item_damage(right, right_row), item_damage(left, left_row)
    local right_full = if right_row then right_row.damage or 0 else 0
    local left_full = if left_row then left_row.damage or 0 else 0
    local item_hit = math.max(3, right_damage + (if code >= 105 and code <= 108 then trunc(left_damage / 2) else 0))
    local dexterity = g == 1 or column == "bow"
    local left_share = 0
    if factor == 0 or dexterity then
        if left_group == 1 then
            left_share, factor, dexterity = trunc(left_full / 2), coefficient.short_sword or 0, true
        elseif left_column == "bow" then
            left_share, factor, dexterity = left_full, coefficient.bow or 0, true
        end
    end
    local weapon_damage = right_full + left_share
    local weapon_mark = dexterity

    dexterity = dexterity or dex_classes[code]

    -- KOP-062 step 5. Derive attacks, defences, hit rates, weight and hand elements.
    local function attack(damage, stat)
        return trunc(0.005 * damage * (stat + 40) + factor * damage * level * stat + 3)
    end
    local ac = sum.item_defence
    local values = {
        attack = if dexterity then attack(weapon_damage, D) else attack(item_hit, S),
        defence = trunc((coefficient.ac or 0) * (level + ac)),
        pvp_defence = trunc((coefficient.ac or 0) * (level + 0.8 * ac)),
        accuracy = (1 + (coefficient.hitrate or 0) * level * D) * sum.hit_rate / 100,
        evasion = (1 + (coefficient.evasionrate or 0) * level * D) * sum.evasion_rate / 100,
        item_defence = ac,
        -- No level term (Q-1758): (stored strength + equipment strength) × 50.
        weight_limit = ((stored.str or 0) + sum.str_b) * WEIGHT_PER_STR,
        cha_equipment = sum.cha_b,
        ko_spell_cha = 0,
        ko_attack_percent = 100,
    }
    -- KOP-122: expose the equipment bonuses for requirements and the character page.
    values.str_bonus, values.sta_bonus, values.dex_bonus = sum.str_b, sum.sta_b, sum.dex_b
    values.int_bonus, values.cha_bonus = sum.int_b, sum.cha_b
    values.elem_r_kind, values.elem_r_amount = element(right_row, right and right.durability == 0)
    values.elem_l_kind, values.elem_l_amount = element(left_row, left and left.durability == 0)
    for _, name in totals do
        if string.sub(name, 1, 4) == "def_" or string.sub(name, 1, 4) == "res_" then
            values[name] = sum[name]
        end
    end

    -- KOP-062 step 6. Apply stat extras, class passives and the snow-zone HP override.
    -- No + 20 (Q-1004): the stock server adds it only to the current HP of a full-HP set.
    local hp_max = trunc((coefficient.hp or 0) * level^2 * T + 0.1 * level * T + trunc(T / 5)) + sum.max_hp_b
    if server_zone(character.zone) == 111 then hp_max = 100 end
    -- KOP-162 (Q-1130). Scale the integer weapon formula by A, read only from the held ko_buff_4 instance.
    local A = status_percent(character, "ko_attack_percent", "ko_buff_4")
    values.attack = trunc(values.attack * A / 100)
    -- KOP-062 step 5, durability 0 in dexterity mode (Q-1132).
    if dexterity then
        local right_broken = right_row ~= nil and right.durability == 0
        local left_broken = left_row ~= nil and left.durability == 0
        if weapon_mark then
            if right_row and left_row then
                if right_broken and left_broken then
                    local W = weapon_damage
                    values.attack = trunc(trunc(0.5 * factor * W * level * D + 0.0025 * W * (D + 40) + 3) * A / 100)
                elseif right_broken or left_broken then
                    local share = if right_broken then right_full else left_share
                    values.attack = trunc(attack(weapon_damage - share + trunc(share / 2), D) * A / 100)
                end
            elseif right_broken or left_broken then
                values.attack = trunc(values.attack / 2)
            end
        elseif right_broken then
            values.attack = trunc(values.attack / 2)
        end
    end
    -- KOP-162. Add the strength excess after scaling.
    if not dexterity then values.attack += math.max(0, (stored.str or 0) - 150) end
    -- 51k §4.3 stat extras use base stamina and intelligence, like the stored strength above.
    local stored_sta = stored.sta or 0
    values.defence += math.max(0, stored_sta - 100)
    values.pvp_defence += trunc(math.max(0, stored_sta - 100) / 3)
    local resistance_bonus = trunc(math.max(0, (stored.int or 0) - 100) / 2)
    local defence_percent = 0
    local points = (character.skill_pages or {})["6"] or 0
    if warrior_classes[code] then
        defence_percent = if points > 80 then 0
            elseif points >= 70 then (if (character.quest_events or {})["51"] == "done" then 30 else 25)
            elseif points >= 55 then 25 elseif points >= 35 then 20 elseif points >= 15 then 15
            elseif points >= 5 then 10 else 0
        local passive_resistance = if points > 80 then 0 elseif points >= 40 then 45 elseif points >= 20 then 30 elseif points >= 10 then 15 else 0
        local shield_multiplier = if left_group == 6 then 2 else 1
        defence_percent *= shield_multiplier
        resistance_bonus += passive_resistance * shield_multiplier
    end
    -- SKS-057 applies these modifiers to the returned maximum after derivation.
    -- Sample that effective maximum for the low-HP passives here.
    local hp_add, hp_factor = 0, 1
    for _, status in character.statuses or {} do
        for _, mod in status.mods do
            if mod.value == "hp_max" then
                hp_add += mod.add
                hp_factor *= mod.percent / 100
            end
        end
    end
    local effective_hp_max = math.clamp(trunc(hp_max * hp_factor + hp_add), 1, MAX_U32)
    if character.hp and character.hp < trunc(effective_hp_max * 30 / 100) then
        if code == 106 or code == 112 then defence_percent += 20 end
        if code == 108 then resistance_bonus += 50 end
    end
    values.res_all = resistance_bonus
    values.defence += trunc(values.defence * defence_percent / 100)
    values.pvp_defence += trunc(values.pvp_defence * defence_percent / 100)
    for _, name in totals do
        if string.sub(name, 1, 4) == "res_" then values[name] += resistance_bonus end
    end

    -- KOP-062 step 7. Choose the magic or fighting-class MP formula.
    -- ÷ 5 is integer division (KOP-061; Q-1601), as in hp_max above.
    local mp_max = sum.max_mp_b
    if (coefficient.mp or 0) ~= 0 then
        mp_max += trunc(coefficient.mp * level^2 * (I + 30) + 0.2 * level * (I + 30) + trunc((I + 30) / 5)) + 20
    elseif (coefficient.sp or 0) ~= 0 then
        mp_max += trunc(coefficient.sp * level^2 * T + 0.1 * level * T + trunc(T / 5))
    end

    -- KOP-062 steps 8 and 9. Bow delay takes precedence; reach checks the right hand first.
    local reach_row = right_row or (left_row and left_row.slot == 4 and left_row)
    local delay = delay_row and delay_row.delay or 0
    local reach = reach_row and reach_row.range or 0
    -- Step 8 (Q-1561): the stock client's cadence T, its base interval times its variant's percent, or 1 s
    -- without the pair of rows. The server row stands when T is 0 or the stock server would refuse swings at T.
    local cadence = client_cadence(delay_item)
    local refused = cadence == 0 or (cadence + 0.1) * 100 < delay or cadence + 0.5 < delay * 0.01
    -- SKS-057 applies post-derivation modifiers. The HP sample above uses their effective maximum.
    local interval = if not refused then cadence elseif delay > 0 then delay * 0.01 else 1
    return {
        hp_max = math.clamp(hp_max, 1, MAX_U32),
        mp_max = math.clamp(mp_max, 0, MAX_U32),
        attack_interval = math.clamp(interval, 0.1, 600),
        attack_reach = if reach_row then math.clamp(reach * 0.1, 0, 100) else UNARMED_REACH,
        -- KOP-062 step 9: 15 m with a right-hand item row, otherwise 0.
        attack_centre_limit = if right_row then 15 else 0,
        values = values,
    }
end

return {derive_stats = derive_stats}
