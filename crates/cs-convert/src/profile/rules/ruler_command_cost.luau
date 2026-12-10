-- KOP-235 (51s §4.4): the stock server's charges, paid from the nation's fund. Prizes and royal orders cost nothing
-- beyond the prize itself (WAR-093 moves the amount).
local EXP_EVENT = {[10] = 300000000, [30] = 900000000, [50] = 1500000000}

return {ruler_command_cost = function(command, rate, amount)
    if command == "coin_event" then
        return (rate or 0) * 50000000
    elseif command == "exp_event" then
        return EXP_EVENT[rate or 0] or 0
    elseif command == "weather" then
        return 100000
    end
    return 0
end}
