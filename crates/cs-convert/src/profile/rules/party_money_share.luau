local function party_money_share(party, taker, amount)
    -- KOP-125: members the engine marks eligible under ISV-053 share by level.
    local recipients, levels = {}, 0
    for _, member in party.members do
        if member.eligible then
            table.insert(recipients, member)
            levels += member.level
        end
    end
    -- Each share is int(amount * level / sum); the engine logs the uncredited remainder.
    local shares = {}
    if levels > 0 then
        -- Split before multiplying so even the largest supported money input stays exact.
        local remainder = math.fmod(amount, levels)
        local whole = (amount - remainder) / levels
        for _, member in recipients do
            table.insert(shares, {character = member.id,
                amount = whole * member.level + math.floor(remainder * member.level / levels)})
        end
    end
    return shares
end

return {party_money_share = party_money_share}
