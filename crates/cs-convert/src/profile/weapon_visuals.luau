-- MAP-162 (Q-1883): 51e §4's choice over the converted item columns. X, the extension row's effect, is the item's
-- `glow_effect` (MAP-324); the magic kind is `rarity`; the item class is the base's `kind`. The profile columns
-- carry the rest: `ko_element_effect` on `items` (the base row's element effect, its ÷ 1000 the elemental glow) and
-- the four element damages on `item_variants`; the extension row's base item is `ko_owner` (0 = none; Q-1891).
local STAFF = 110

local function weapon_visuals(item)
    local extension_effect = item.glow_effect or 0
    local base_effect = math.floor(item.ko_element_effect / 1000)
    local fire, ice, lightning, poison =
        item.ko_fire_damage, item.ko_ice_damage, item.ko_lightning_damage, item.ko_poison_damage
    local glow = extension_effect

    if base_effect > 0 and extension_effect > 0 then
        if item.kind == STAFF then
            -- The strongest of fire, ice and lightning, a tie going to the earlier; with all three 0, no glow (Q-1896).
            if fire == 0 and ice == 0 and lightning == 0 then
                glow = 0
            elseif fire >= ice and fire >= lightning then
                glow = base_effect
            elseif ice >= lightning then
                glow = base_effect + 10
            else
                glow = base_effect + 20
            end
        elseif item.ko_owner == 0 then
            glow = base_effect
        end
    end

    local kind = item.rarity
    local threshold = if kind == 4 or kind == 6 or kind == 11 or kind == 12 then 1 else 64
    local trail = if fire >= threshold then {255, 255, 0, 255}
        elseif ice >= threshold then {180, 200, 255, 255}
        elseif lightning >= threshold then {30, 150, 240, 255}
        elseif poison >= threshold then {255, 0, 255, 255}
        else {255, 255, 255, 255}
    return {
        glow_effect = if glow > 0 then glow else nil,
        trail_colour = trail,
        hit_effect = if extension_effect > 0 then extension_effect + 2 else nil,
    }
end

return {weapon_visuals = weapon_visuals}
