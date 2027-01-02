return {mail_capacity = function(character)
    -- KOP-218: 20 (every stock player is premium, KOP-139 item 10), 10 with `ko.premium` `none`; with `accounts`
    -- (KOP-361) 20 for an account with premium.
    local premium = PREMIUM == 1 or (PREMIUM == 2 and (character.premium or 0) ~= 0)
    return if premium then 20 else 10
end}
