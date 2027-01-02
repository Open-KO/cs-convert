local function drop_rate(npc, owner)
    -- KOP-125: stock drop tables run at their recorded rates. KOP-361 (Q-2719): with `ko.premium` `accounts`, 1 + 0.3
    -- × the owner's premium members / its members (1.3 for a character owner with premium); where the engine gives
    -- no member counts, a character owner with premium draws at 1.3 and a party at 1.
    if PREMIUM ~= 2 or owner == nil then
        return 1.0
    end
    local members, premium = owner.members, owner.premium_members
    if members ~= nil and premium ~= nil and members > 0 then
        return 1 + 0.3 * math.min(premium, members) / members
    end
    if owner.kind == "character" and (owner.premium or 0) ~= 0 then
        return 1.3
    end
    return 1.0
end

return {drop_rate = drop_rate}
