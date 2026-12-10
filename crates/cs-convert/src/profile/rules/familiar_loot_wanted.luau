return {familiar_loot_wanted = function(owner, item, count, filter)
    -- KOP-265: only an item with a resolved variant (ITM-027); money is always taken by the engine (FMS-082).
    if item.variant == nil then return false end
    if item.rarity == 4 then return true end
    if (item.ko_stack == 1 or item.ko_stack == 2) and filter.stackable then return true end
    -- The combined unit price already includes the variant's factor (MAP-322/323).
    return trunc((item.price or 0) / 4) >= filter.min_value
end}
