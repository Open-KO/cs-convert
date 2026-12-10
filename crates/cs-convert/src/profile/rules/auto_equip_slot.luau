local function auto_equip_slot(player, item)
    -- KOP-121: hand choices depend on occupancy and the right item's wear position.
    local equipment, wear = player.equipment or {}, item.ko_wear_raw or item.ko_wear
    local right, left = equipped(equipment, "right_hand"), equipped(equipment, "left_hand")
    if wear == 0 then return if not right or left or right.ko_wear == 3 then SLOT_RIGHT_HAND else SLOT_LEFT_HAND end
    if wear == 3 or wear == 4 then
        if right and left then return nil end
        return if wear == 3 then SLOT_RIGHT_HAND else SLOT_LEFT_HAND
    end

    -- KOP-121: fill the second ear, ring or weapon costume slot before replacing the first.
    local function paired(first, second)
        return slot_id(if equipped(equipment, first) and not equipped(equipment, second) then second else first)
    end
    if wear == 10 then return paired("right_ear", "left_ear") end
    if wear == 12 then return paired("right_ring", "left_ring") end
    if wear == 100 then return paired("costume_right", "costume_left") end

    -- KOP-121: fixed wear positions; the remaining positions have no automatic slot.
    local fixed = {[1]="right_hand", [2]="left_hand", [7]="head", [11]="neck", [5]="upper",
        [20]="shoulder", [14]="belt", [6]="lower", [8]="hands", [9]="feet",
        [101]="costume_right", [102]="costume_left", [107]="costume_head", [105]="costume_upper"}
    return slot_id(fixed[wear])
end

return {auto_equip_slot = auto_equip_slot}
