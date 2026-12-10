return {party_form_clan_only = function(inviter, invitee)
    -- KOP-180: true only when the first invitee is non-exempt and needs the shared-clan exception to form the party.
    return not party_exempt(invitee) and not server_in_band(inviter, invitee) and same_clan(inviter, invitee)
end}
