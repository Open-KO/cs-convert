-- KOP-067 (WLD-111): an ordinary gain of 1 through 100000 becomes amount × p / 100, where p is the held status
-- mod `ko_experience_percent` (MAP-493), default 100. Larger inputs pass through.
-- KOP-361: with `ko.premium` `accounts`, an account with premium then gains int(amount × 1.2), on ordinary gains only.
local function experience_gain(character, amount)
    if amount > 100000 then return amount end
    local percent = status_percent(character, "ko_experience_percent")
    local gain = trunc(amount * percent / 100)
    if PREMIUM == 2 and (character.premium or 0) ~= 0 then
        gain = trunc(gain * 12 / 10)
    end
    return gain
end

return {experience_gain = experience_gain}
