-- KOP-121: an empty requirement list accepts any value.
local function contains(values, value)
    for _, entry in values or {} do
        if entry == value then return true end
    end
    return false
end

local function permits(values, value)
    return not values or #values == 0 or contains(values, value)
end

-- KOP-121 and ISV-042: accept flags as a list or a keyed view.
local function has_flag(flags, name)
    if not flags then return false end
    return flags[name] == true or contains(flags, name)
end
