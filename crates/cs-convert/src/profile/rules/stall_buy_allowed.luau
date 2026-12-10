return {stall_buy_allowed = function(buyer, owner)
    -- KOP-282 (51v §2.9, Q-883): the same nation, or the stall is in the neutral town (zone 210).
    return buyer.nation == owner.nation or owner.zone == NEUTRAL_TOWN
end}
