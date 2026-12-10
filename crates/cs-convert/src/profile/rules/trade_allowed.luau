local function trade_allowed(a, b)
    -- KOP-124: same nation, or either character is in the neutral town (zone 210).
    return a.nation == b.nation or a.zone == NEUTRAL_TOWN or b.zone == NEUTRAL_TOWN
end

return {trade_allowed = trade_allowed}
