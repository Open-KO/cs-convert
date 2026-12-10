-- KOP-098 and KOP-102 (MAP-235, MAP-322; 51i §4.9): the follow and chase distance. Half the two radii, or a sixth
-- against a template of `marker_class` 1 (stock looks 6200, MAP-251), plus the weapon's reach: the right-hand
-- item's, or else a two-handed left-hand item's (wear position 4, a bow). A missing hand adds no reach.
local WEAR_TWO_HANDS_LEFT = 4

local function item_row(id)
    if id == nil then return nil end
    return lookup("items", id) or lookup("items", id - id % VARIANT_DIVISOR)
end

local function reach(hands)
    local right = item_row(hands.right)
    if right then return right.reach or 0 end
    local left = item_row(hands.left)
    if left and left.ko_wear == WEAR_TWO_HANDS_LEFT then return left.reach or 0 end
    return 0
end

return {attack_distance = function(attacker, target)
    local template = target.template
    local divisor = if template and template.marker_class == 1 then 6 else 2
    -- A non-siege form strikes with the inventory hands; otherwise the displayed hands (worn items, or a replacing
    -- form's MAP-495 hand items, SKC-074).
    local hands = if attacker.form ~= nil and not attacker.form_siege then attacker.inventory_hands else attacker.hands
    -- The single output `metres` is returned as itself.
    return (attacker.radius + target.radius) / divisor + reach(hands)
end}
