-- KOP-139 item 11 (shared, ISV-140): the named values MAP-406, MAP-410 and IWN-012 test as `check.<key>`.
local function item_check_values(character, item)
    local title = equip_title(character)
    return {
        class_ok = if class_ok(character, item) then 1 else 0,
        equip_title = title,
        title_overlap = if bit32.band(title, item.ko_title or 0) ~= 0 then 1 else 0,
        bow_only = if bow_only(character) then 1 else 0,
        int_need = int_need(item),
    }
end

return {item_check_values = item_check_values}
