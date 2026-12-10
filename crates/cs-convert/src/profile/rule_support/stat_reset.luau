-- KOP-193 (51r §2.7, MAP-572): KOP-171's skill reset price without its × 1.5 skill factor, with its discount.
local function stat_reset_price_of(character)
    local level = character.level
    local price = trunc((2 * level)^3.4 / 100) * 100
    price = trunc(price * (if level < 30 then 0.4 elseif level < 60 then 1 else 1.5))
    local national = wars and wars[1]
    local winner = national and national.last_winner
    -- KOP-129: `ko.reset_discount` is the `ko/constants` row (mode 0–2), read when the rule runs.
    local discount = RESET_DISCOUNT
    if discount == 2 or (discount == 1 and winner ~= nil and winner == character.nation) then
        price = trunc(price * 0.5)
    end
    return math.min(price, MAX_MONEY)
end

local STAT_RESET_STATS = {"str", "sta", "dex", "int", "cha"}
