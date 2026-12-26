local yellow, red = 0xffffff00, 0xffff3b3b

local function refuse(kind, text, colour)
    return {kind = kind, text = if type(text) == "number" then "ko.text." .. text else text, colour = colour}
end

return {skill_client_check = function(character, skill, target, point, stage)
    local id = skill.id
    -- CONV-070 (Q-2317): a later client's skill holding a value of unknown meaning can't be used; refused first.
    if lookup("ko/later_unusable", id) then return refuse("not_allowed") end
    local main = lookup("ko/skill_magic_main", id)
    local form = lookup("ko/skill_magic_6", id)
    if stage == "pre" then
        -- KOP-175. Target-dependent casts and transformation nation.
        if id == 500038 and not character.selected_buddy then return refuse("no_target", 7616, yellow) end
        if id == 501011 and not target then return refuse("no_target", 7680, yellow) end
        if nation_mismatch(character, form) then return refuse("not_allowed", 1907, 0xffff0000) end
    elseif stage == "first" then
        -- KOP-175 and SKC-040: proceed on a mendable worn item, else the final refusal 15152.
        if mending(skill) and not mendable(character) then return refuse("no_item", 15152, red) end
    elseif stage == "stones" then
        -- KOP-175. Print the stone-specific error.
        local item, group = stone(main)
        if item and carried(character, item) == 0 then return refuse("no_item", 7605 + group, yellow) end
    elseif stage == "gem" then
        -- KOP-175. The type-6 row determines the number of gems.
        if form and carried(character, gem) < (form.scroll_count or 0) then
            return refuse("no_item", 7626, yellow)
        end
    elseif stage == "last" then
        -- KOP-175. Check the class digit, transformed archery, then unique monsters.
        if form and (form.scroll_count or 0) ~= 0 then
            local digits = tostring(form.allowed_classes or 0)
            -- KOP-175 and 51g §2.12. Thousands, hundreds, tens and units encode the four families.
            local family = character.class % 100
            if family > 4 then family = math.floor((family - 5) / 2) + 1 end
            local digit = string.sub("0000" .. digits, #digits + family, #digits + family)
            if digit == "0" then return refuse("not_allowed", 4002, red) end
        end
        -- 51n §3.2: archery in a form other than a siege look or a bow look.
        local look = form_look(character)
        if main and main.first_detail_type == 2 and look ~= nil and not siege_looks[look] and not bow_looks[look] then
            return refuse("form", 7650, yellow)
        end
        if unique_target(skill, target) then return refuse("bad_target", "ko.extra.unique", yellow) end
    end
    return {kind = "ok"}
end}
