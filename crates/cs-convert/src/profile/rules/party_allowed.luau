-- KOP-181 (Q-1141): the clan id of a view, with no clan counted as one id (0).
local function clan_id(view)
    local clan = view.clan
    return if clan ~= nil and clan.id ~= nil then clan.id else 0
end

-- Whether a view stands in an area of `code` (WLD-110 `areas`; a nil list holds none).
local function holds(view, code)
    for _, area in ipairs(view.areas or {}) do
        if area == code then return true end
    end
    return false
end

-- KOP-181 (Q-2492): zone 480's two clan rings, and its middle, where a party is never formed.
local RINGS = {38, 39}
local MIDDLE = 30

-- Whether both views stand in one ring and neither in the middle.
local function in_one_ring(inviter, invitee)
    if holds(inviter, MIDDLE) or holds(invitee, MIDDLE) then return false end
    for _, ring in ipairs(RINGS) do
        if holds(inviter, ring) and holds(invitee, ring) then return true end
    end
    return false
end

return {party_allowed = function(inviter, invitee, clan_only)
    -- KOP-181 (NQS-061). Zones are CS full ids (MAP-144): different nations may party only in 210 and 550.
    local zone = inviter.zone
    if inviter.nation ~= invitee.nation and zone ~= 210 and zone ~= 550 then return "nation" end
    -- 300 refuses players of different clans (the stock -8, text 3420). In 480 both must stand in one clan ring, else
    -- the region refuses (-9, text 3430), and there they must be of one clan (Q-2492).
    if zone == 300 and clan_id(inviter) ~= clan_id(invitee) then return "clan_zone" end
    if zone == 480 then
        if not in_one_ring(inviter, invitee) then return "region" end
        if not same_clan(inviter, invitee) then return "clan_zone" end
    end
    -- A clan-only party refuses a non-exempt invitee outside the leader's clan (the stock -4, text 3416).
    if clan_only and not party_exempt(invitee) and not same_clan(inviter, invitee) then return "clan" end
    return "ok"
end}
