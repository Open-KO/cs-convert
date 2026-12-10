return {menu_allowed = function(character, npc, menu, choice)
    -- KOP-283: only the rental NPC (template type 78) at its root menu, `npc.template.menu` (MAP-793).
    local template = npc.template
    if template == nil or template.type ~= 78 or template.menu ~= menu.id then
        return {code = "ok"}
    end
    if choice == nil then
        -- Opening the root: refused unless `ko.rental.beginner` (10747, the stock server's restricted answer).
        if RENTAL_BEGINNER == 1 then
            return {code = "ok"}
        end
        return {code = "unavailable", detail = {text = "ko.rental.unavailable", args = {}}}
    end
    -- A root choice on `btn_01` above level 30 (10711).
    local entry = menu.choices[choice + 1]
    if entry ~= nil and entry.control == "btn_01" and character.level > 30 then
        return {code = "requirements", detail = {text = "ko.rental.level_max", args = {}}}
    end
    return {code = "ok"}
end}
