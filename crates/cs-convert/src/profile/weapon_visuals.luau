-- MAP-162. The item view supplies the base and extension fields from 51g §2.6–2.7.
local function weapon_visuals(item)
    local base_effect = math.floor(item.element_effect / 1000)
    local extension_effect = item.weapon_effect
    local glow = extension_effect
    local fire, ice, lightning, poison = item.fire_damage, item.ice_damage, item.lightning_damage, item.poison_damage

    if base_effect > 0 and extension_effect > 0 then
        if item.item_kind == 110 then
            if fire >= ice and fire >= lightning then
                glow = base_effect
            elseif ice >= lightning then
                glow = base_effect + 10
            else
                glow = base_effect + 20
            end
        elseif item.owning_base_item == 0 then
            glow = base_effect
        end
    end

    local kind = item.variant_kind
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
