local function carry_capacity(character)
    -- KOP-122: the effective KOP-062 weight limit in tenths; reaching it exactly is allowed.
    return math.clamp(trunc(character.stats.weight_limit or 0), 0, MAX_U32)
end

return {carry_capacity = carry_capacity}
