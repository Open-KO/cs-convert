local function drop_money(npc, owner, rng)
    -- KOP-125: no player owner, no drop. MAP-419 stores the stock amount in both limits.
    if owner == nil then return 0 end
    local money = npc.template.money_min or npc.template.money or 0
    local amount = trunc(math.max(0, money) * rand(rng, 70, 100) / 100)
    -- KOP-125, KOP-130: 32767 is credited; only higher rolls are replaced by 32000.
    return if amount > 32767 then 32000 else amount
end

return {drop_money = drop_money}
