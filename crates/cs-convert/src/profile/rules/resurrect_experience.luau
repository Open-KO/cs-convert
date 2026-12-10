return {resurrect_experience = function(target)
    return not target.last_death or target.last_death.source_kind ~= "player"
end}
