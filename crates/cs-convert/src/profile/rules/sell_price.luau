local function sell_price(character, item, instance)
    -- KOP-123, KOP-129: stock-flag mode returns the server flag per unit.
    if SALE_RULE == 1 then
        return price_flag(item)
    end
    -- KOP-123: a zero price stays zero, and sale kind 1 pays full client price.
    local price = item.price or 0
    if price == 0 or item.ko_sale == 1 then return price end
    -- KOP-361: with `ko.premium` `accounts`, only an account with premium sells at the premium divisor.
    local premium = PREMIUM == 1 or (PREMIUM == 2 and (character.premium or 0) ~= 0)
    return math.max(1, trunc(price / (if premium then PREMIUM_SALE_DIVISOR else SALE_DIVISOR)))
end

return {sell_price = sell_price}
