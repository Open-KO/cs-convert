-- PRM-020, KOP-361 (51p §2.6): with `ko.premium` `accounts`, an account with premium picks up min(int(a × 1.33),
-- 32,700) of a picked-up bundle or a party share a, when that is more than a; everyone else, a.
return {money_gain = function(character, source, amount)
    if PREMIUM ~= 2 or (character.premium or 0) == 0 or amount >= 32700 then
        return amount
    end
    return math.max(amount, math.min(trunc(amount * 133 / 100), 32700))
end}
