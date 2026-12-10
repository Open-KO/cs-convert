return {skill_point_spend = function(character, page, n)
    -- KOP-171. Page eight is also capped by levels earned after 60.
    local points = (character.skill_pages or {})[tostring(page)] or 0
    return if page == 8 and points + n > character.level - 60 then "refused" else "ok"
end}
