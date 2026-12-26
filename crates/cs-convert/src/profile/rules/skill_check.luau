local function refuse(kind, text)
    return {kind = kind, detail = if text then {text = text, args = {}} else nil}
end

return {skill_check = function(caster, skill, target, point)
    -- CONV-070 (Q-2317): a later client's skill holding a value of unknown meaning can't be used; refused first.
    if lookup("ko/later_unusable", skill.id) then return refuse("not_allowed") end
    -- KOP-176. Reject explicitly named protected players, including helpful targets.
    if target and target.kind == "player" and target.protected then return refuse("bad_target") end
    if caster.kind ~= "player" then return {kind = "ok"} end
    local id = skill.id
    -- KOP-227 and MAP-645: in zone 640 (stock 111) while war 2 is open only skill 490077 is accepted.
    local snow = wars and wars[2]
    if server_zone(caster.zone) == 111 and snow and snow.state == "open" and id ~= 490077 then
        return refuse("zone")
    end
    -- A missing client main row supplies no stone-group test.
    local item = stone(lookup("ko/skill_magic_main", id))
    if item and carried(caster, item) == 0 then return refuse("no_item") end

    -- KOP-176 and MAP-530. Combo checks use stock weapon groups.
    if id == 1055 or id == 2055 or id == 1056 or id == 2056 then
        local equipment = caster.equipment or {}
        local right, left = world_hand(equipment, SLOT_RIGHT_HAND), world_hand(equipment, SLOT_LEFT_HAND)
        local r, l = weapon_group(item_row(right)), weapon_group(item_row(left))
        if id == 1055 or id == 2055 then
            if not (right and left and ((r >= 2 and r <= 4) or (l >= 2 and l <= 4))) then
                return refuse("weapon")
            end
        elseif left or r < 2 or r > 5 then
            return refuse("weapon")
        end
    end
    if unique_target(skill, target) then return refuse("bad_target", "ko.extra.unique") end
    if mending(skill) and not mendable(caster) then return refuse("no_item", "ko.text.15152") end
    if nation_mismatch(caster, lookup("ko/skill_magic_6", id)) then return refuse("form", "ko.text.1907") end
    return {kind = "ok"}
end}
