return {clan_leave_refund = function(character, clan, donated)
    -- KOP-218: ⌊donated × 0.3⌋ (text 15734), exact for every u53 amount.
    local tens = trunc(donated / 10)
    return tens * 3 + trunc((donated - tens * 10) * 3 / 10)
end}
