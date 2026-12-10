return {map_voter = function(character, place)
    -- KOP-235: places 1 to 10 in the voter's national list, the rows shown on the board (KOP-233); nil is refused.
    return place ~= nil and place >= 1 and place <= 10
end}
