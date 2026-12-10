-- KOP-061 and KOP-062 step 6. Broken equipment contributes a tenth of its damage.
local function item_damage(item, row)
    if not row then return 0 end
    return if item.durability == 0 then trunc((row.damage or 0) / 10) else row.damage or 0
end
