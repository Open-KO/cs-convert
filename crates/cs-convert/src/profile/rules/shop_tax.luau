local function shop_tax(character, shop, tax)
    -- KOP-123 (Q-651): the nation's rate (WAR-094) where the zone has `tax_nation`; the castle town's rate − 10 (the
    -- stock client sets its tariff to the castle rate itself, but to the nation rate + 10); otherwise 0.
    if tax.kind == "nation" then return tax.rate end
    if tax.kind == "castle" then return tax.rate - 10 end
    return 0
end

return {shop_tax = shop_tax}
