return {mail_capacity = function(character)
    -- KOP-218: 20 (every stock player is premium, KOP-139 item 10), 10 with `ko.premium` `none`.
    return if PREMIUM == 1 then 20 else 10
end}
