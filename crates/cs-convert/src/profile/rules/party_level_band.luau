return {party_level_band = function(level)
    -- KOP-180. The signature bounds `low` at 1, so the stock 0 (L = 8) is written as 1: both admit every level.
    local low, high = party_band(level)
    return {low = math.max(low, 1), high = math.max(high, 1)}
end}
