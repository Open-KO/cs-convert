-- KOP-121 (shared, ISV-031): moves wholly within the inventory (MAP-400 areas 0 to 4) are refused while
-- disarmed, or in a siege look when the source item's base is outside 389084000 to 389104000.
local SIEGE_FIRST, SIEGE_LAST = 389084000, 389104000

local function in_inventory(place)
    return place ~= nil and place.area >= 0 and place.area <= 4
end

local function can_move(character, item, from, to)
    if not (in_inventory(from) and in_inventory(to)) then return "ok" end
    local states = character.states or {}
    if states.disarmed == true or contains(states, "disarmed") then return "not_allowed" end
    local base = item.base or 0
    if siege_form(character) and (base < SIEGE_FIRST or base > SIEGE_LAST) then return "not_allowed" end
    return "ok"
end

return {can_move = can_move}
