return {party_level_ok = function(inviter, invitee, side)
    -- KOP-180. The same non-zero clan excuses an out-of-band invite on both sides.
    if same_clan(inviter, invitee) then return true end
    if side == "server" then
        return party_exempt(invitee) or server_in_band(inviter, invitee)
    end
    -- The client: the inviter's level in the band of the invitee's level.
    return in_party_band(inviter.level, invitee.level)
end}
