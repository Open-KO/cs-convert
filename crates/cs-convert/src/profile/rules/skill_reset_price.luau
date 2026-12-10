return {skill_reset_price = function(character)
    -- KOP-171 and KOP-040. Round to hundreds, then truncate after each multiplier.
    local level = character.level
    local price = trunc((2 * level)^3.4 / 100) * 100
    price = trunc(price * (if level < 30 then 0.4 elseif level < 60 then 1 else 1.5))
    price = trunc(price * 1.5)
    -- `ko.reset_discount`: mode 2 halves for everyone; mode 1 only for the nation that won the last national war
    -- (WAR-121's `wars[1].last_winner`, KOP-220); mode 0 and mode 1 without a winner charge full price.
    local national = wars and wars[1]
    local winner = national and national.last_winner
    -- KOP-129: `ko.reset_discount` is the `ko/constants` row (mode 0–2), read when the rule runs.
    local discount = RESET_DISCOUNT
    if discount == 2 or (discount == 1 and winner ~= nil and winner == character.nation) then
        price = trunc(price * 0.5)
    end
    return math.min(price, MAX_MONEY)
end}
