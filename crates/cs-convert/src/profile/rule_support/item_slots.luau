-- KOP-100, KOP-121: WLD-110 names equipment slots, while rules return numeric IDs.
local slot_ids = {right_ear=0, head=1, left_ear=2, neck=3, upper=4,
    belt=6, right_ring=8, lower=9, left_ring=10, hands=11, feet=12,
    shoulder=13, cloak=14, costume_head=15, costume_right=16, costume_left=17, costume_upper=18}

local function slot_id(key)
    if key == "right_hand" then return SLOT_RIGHT_HAND end
    if key == "left_hand" then return SLOT_LEFT_HAND end
    return slot_ids[key]
end

local function equipped(equipment, key)
    return equipment[key] or equipment[tostring(slot_id(key))]
end
