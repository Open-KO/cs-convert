local function buy_price(character, item, entry, tax_percent)
    -- KOP-123, ISV-061: a national-point entry (currency other than 0) keeps its explicit price.
    if (entry.currency or 0) ~= 0 then return entry.price or item.price or 0 end
    -- A coin entry's base is its explicit untaxed price or P; only projected flag 0 is taxed.
    local base = entry.price or item.price or 0
    if price_flag(item) ~= 0 then return bounded_money(base) end
    return bounded_money(base + trunc(base * tax_percent / 100))
end

return {buy_price = buy_price}
