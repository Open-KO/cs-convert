-- KOP-061, KOP-161 and SKS-057. An absent status list carries no modifiers.
local function status_percent(entity, value, key)
    local percent = 100
    for _, status in entity.statuses or {} do
        if key and status.status ~= key then continue end
        for _, mod in status.mods or {} do
            if mod.value == value then percent *= (mod.percent or 100) / 100 end
        end
    end
    return percent
end
