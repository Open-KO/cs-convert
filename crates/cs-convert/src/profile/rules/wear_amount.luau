local function wear_amount(event, character, item, amount)
    -- KOP-122: direct type 4 wears its stated amount only from ten onward.
    if event == "skill" then return if amount >= 10 then amount else 0 end
    -- KOP-122: the engine selects items by their wear channel.
    if event == "attack" or event == "defence" then return trunc(math.sqrt(amount / 10)) end
    return 0
end

return {wear_amount = wear_amount}
