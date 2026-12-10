return {skill_reset_allowed = function(character)
    -- KOP-171. Reset becomes available at level ten.
    return if character.level < 10 then "not_allowed" else "ok"
end}
