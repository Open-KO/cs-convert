return {clan_auto_share = function(character, clan, gain)
    -- KOP-218: the clan gets ⌊gain × 0.1⌋ while the method is `auto` (§17.1 Q3).
    return trunc(gain / 10)
end}
