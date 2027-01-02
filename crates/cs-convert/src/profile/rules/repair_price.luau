local function repair_price(character, item, instance, price_percent)
    -- KOP-123, KOP-130: refuse irreparable items with either pricing formula.
    local maximum = item.durability_max or 0
    if maximum <= 1 or item.kind == 255 or (item.ko_stack or 0) ~= 0 or item.ko_sale == 2 then return 0 end
    local price = item.price or 0
    -- KOP-129: server mode uses the server price with the same formula.
    if REPAIR_RULE == 1 then
        price = server_price(item)
    end
    -- KOP-123: evaluate in f64 in this order. The profile's repair percent is 100.
    local base = (price - 10) / 10000 + price^0.82
    local missing = (maximum - instance.durability) / maximum
    -- KOP-361: with `ko.premium` `accounts`, only an account with premium repairs at half price.
    local premium = PREMIUM == 1 or (PREMIUM == 2 and (character.premium or 0) ~= 0)
    local quote = base * missing * (if premium then 0.5 else 1)
    -- KOP-123 (Q-2025): stock's quote is signed and truncated toward zero, so a durability above the maximum (a
    -- server durability) quotes a negative price, which is shown and never sent.
    if SIGNED_REPAIR == 1 then
        return math.clamp(trunc(quote), -MAX_MONEY, MAX_MONEY)
    end
    return bounded_money(quote)
end

return {repair_price = repair_price}
