-- KOP-061 and ARCH-055: whole nonnegative money within the Luau integer range.
local function bounded_money(value)
    return math.clamp(trunc(value), 0, MAX_MONEY)
end

-- KOP-123: the MAP-261 `ko/item_prices` row by `item.id`, read on both sides. Without a row the repair base is
-- the client price P and the flag is `ko_sale`.
local function price_row(item)
    return lookup("ko/item_prices", item.id)
end

local function price_flag(item)
    local row = price_row(item)
    return if row then row.sell_flag or 0 else item.ko_sale or 0
end

local function server_price(item)
    local row = price_row(item)
    return if row then row.buy_price or 0 else item.price or 0
end
