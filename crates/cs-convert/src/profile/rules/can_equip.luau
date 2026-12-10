local function can_equip(character, item, slot)
    -- KOP-121 step 1: ITM-040 slot constraints.
    if not item or not contains(item.slots, slot) then return false end
    local equipment = character.equipment or {}
    for worn_slot, worn in equipment do
        local id = slot_id(worn_slot) or tonumber(worn_slot)
        if id ~= slot and (contains(worn.blocks, slot) or contains(item.blocks, id)) then
            return false
        end
    end

    -- KOP-121 step 2: costumes and ordinary equipment use disjoint slots.
    if (slot >= 15 and slot <= 18) ~= (item.rarity == 8) then return false end

    -- KOP-121: under a bow-only look (2600, 1631) a hand slot takes only kinds 70 to 79 (IWN-012's first row).
    if (slot == SLOT_RIGHT_HAND or slot == SLOT_LEFT_HAND) and bow_only(character) then
        local kind = item.kind or 0
        if kind < 70 or kind > 79 then return false end
    end

    -- KOP-121 step 3: MAP-406's rows in stock order (race, class, level, rank, title, base stats).
    local race = item.ko_race
    if race and race ~= 0 and race ~= 20 and race ~= 30 and race <= 100 and race ~= character.race then return false end
    if not class_ok(character, item) then return false end
    if not permits(item.races, character.race) then return false end
    if SERVER_RACE == 1 then
        local row = item_row(item)
        local race = row and row.race or 0
        if race ~= 0 and race ~= character.race then return false end
    end
    if item.ko_wear == 17 or item.state == 2 then
        local maximum = item.level_max or 0
        if character.level < (item.level_min or 0) or (maximum > 0 and character.level > maximum) then
            return false
        end
    end
    -- KOP-139 item 11: equip rank 0, so a combined rank requirement of 1 to 99 fails; title compares numerically.
    local rank = item.ko_rank or 0
    if rank > 0 and rank < 100 then return false end
    if equip_title(character) < (item.ko_title or 0) then return false end
    -- MAP-406 (Q-1108, Q-1109): the base stats, without equipment bonuses; intelligence against int_need.
    local stats = character.stats or {}
    for _, stat in {"str", "sta", "dex", "int", "cha"} do
        local required = if stat == "int" then int_need(item) else item["req_" .. stat] or 0
        if (stats[stat] or 0) < required then return false end
    end

    -- KOP-121 step 4: reject the item-state flag after the requirement checks.
    return not (item.no_equip or has_flag(item.state_flags, "no_equip") or has_flag(item.flags, "no_equip"))
end

return {can_equip = can_equip}
