-- KOP-181 (Q-1141): the clan id of a view, with no clan counted as one id (0).
local function clan_id(view)
    local clan = view.clan
    return if clan ~= nil and clan.id ~= nil then clan.id else 0
end

return {party_allowed = function(inviter, invitee, clan_only)
    -- KOP-181 (NQS-061). Zones are CS full ids (MAP-144): different nations may party only in 210 and 550.
    local zone = inviter.zone
    if inviter.nation ~= invitee.nation and zone ~= 210 and zone ~= 550 then return "nation" end
    -- A clan-only party refuses a non-exempt invitee outside the leader's clan (the stock −4, text 3416).
    if clan_only and not party_exempt(invitee) and not same_clan(inviter, invitee) then return "clan" end
    -- 300 refuses players of different clans; 480 refuses unless both are in the same clan (the stock −8, text 3420).
    if zone == 300 and clan_id(inviter) ~= clan_id(invitee) then return "clan_zone" end
    if zone == 480 and not same_clan(inviter, invitee) then return "clan_zone" end
    return "ok"
end}
