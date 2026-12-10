return {familiar_experience_next = function(kind, level)
    -- KOP-263 (no stock rule): 100 × level² (level 10: 10,000; level 98: 960,400).
    return 100 * level * level
end}
