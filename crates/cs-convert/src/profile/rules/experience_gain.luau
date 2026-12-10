-- KOP-067 (WLD-111): an ordinary gain of 1 through 100000 becomes amount × p ÷ 100, where p is the held status
-- mod `ko_experience_percent` (MAP-493), default 100. Larger inputs pass through.
local function experience_gain(character, amount)
    if amount > 100000 then return amount end
    local percent = status_percent(character, "ko_experience_percent")
    return trunc(amount * percent / 100)
end

return {experience_gain = experience_gain}
