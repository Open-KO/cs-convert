local function storage_open(character)
    -- KOP-124: the fee applies only in the two specified event zones.
    local fee = if character.zone == 110 or character.zone == 120 then STORAGE_FEE else 0
    return {code = "ok", fee = fee}
end

return {storage_open = storage_open}
