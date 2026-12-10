-- KOP-061 and Q-842. WLD-110 indexes equipment by the authored slot key.
local function world_hand(equipment, slot)
    local row = lookup("equipment_slots", slot)
    if row then return equipment[row.key] end
    return hand(equipment, slot)
end

local function world_item_row(item)
    return if item then lookup("ko/item_combat", item.id) else nil
end
