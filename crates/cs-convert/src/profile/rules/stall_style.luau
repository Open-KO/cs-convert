return {stall_style = function(character)
    -- KOP-282: 0; 1 when `ko.stalls.wide_style` (MAP-806).
    return if STALL_WIDE_STYLE == 1 then 1 else 0
end}
