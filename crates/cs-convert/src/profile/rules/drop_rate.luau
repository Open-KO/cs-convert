local function drop_rate(npc, owner)
    -- KOP-125: stock drop tables run at their recorded rates.
    return 1.0
end

return {drop_rate = drop_rate}
