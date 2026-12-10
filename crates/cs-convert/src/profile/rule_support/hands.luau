-- KOP-061. The pinned equipment map uses string keys (ARCH-055).
local function hand(equipment, slot)
    return equipment[tostring(slot)] or equipment[slot]
end

local function item_row(item)
    return if item then lookup("ko/item_combat", (item.number or item.id)) else nil
end

local function weapon_group(row)
    return if row then trunc((row.kind or 0) / 10) else 0
end
