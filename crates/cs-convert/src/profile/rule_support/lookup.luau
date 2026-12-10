-- KOP-061 and TBL-040. Missing tables and rows carry no bonuses.
local function lookup(name, key)
    local source = tables[name]
    return if source and key ~= nil then source:get(key) else nil
end
