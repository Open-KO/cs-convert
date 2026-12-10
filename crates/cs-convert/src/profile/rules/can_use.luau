local function can_use(character, item, target)
    -- KOP-121: resurrection scrolls can bypass the alive check.
    if character.hp == 0 and not (item.use_dead or has_flag(item.flags, "use_dead")) then return "dead" end
    -- KOP-121: empty race/class lists are unrestricted.
    if not permits(item.races, character.race) or not permits(item.classes, character.class)
        or character.level < (item.level_min or 0) then return "requirements" end
    return "ok"
end

return {can_use = can_use}
