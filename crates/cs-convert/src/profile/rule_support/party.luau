-- KOP-180 (51o §4.1, MAP-565). The stock band of level L: low = min(L − 8, int(2L ÷ 3)), then 1 when negative (0 stays
-- 0); high = min(80, max(L + 8, int(1.5L))).
local function party_band(level)
    local low = math.min(level - 8, trunc(level * 2 / 3))
    if low < 0 then low = 1 end
    return low, math.min(80, math.max(level + 8, trunc(level * 1.5)))
end

local function in_party_band(level, around)
    local low, high = party_band(around)
    return level >= low and level <= high
end

-- KOP-180: the same non-zero clan in the entity view (CSS-078 `clan.id`).
local function same_clan(a, b)
    local x, y = a.clan, b.clan
    return x ~= nil and y ~= nil and x.id ~= nil and x.id ~= 0 and x.id == y.id
end

-- KOP-180: on the server an invitee with quest 50 active passes the level and clan-only checks.
local function party_exempt(invitee)
    local events = invitee.quest_events
    return events ~= nil and events["50"] == "active"
end

-- KOP-180: the server tests the invitee against the inviter's band; `ko.party.server_band` false selects the client
-- direction (the inviter against the invitee's band) for this comparison only.
local function server_in_band(inviter, invitee)
    if PARTY_SERVER_BAND == 1 then return in_party_band(invitee.level, inviter.level) end
    return in_party_band(inviter.level, invitee.level)
end
