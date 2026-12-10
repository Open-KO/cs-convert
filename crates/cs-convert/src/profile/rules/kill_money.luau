return {kill_money = function(context)
    -- KOP-225 and KOP-227: first, in zone 640 while war 2 is open, the killer gains 2,000 and the victim loses nothing,
    -- even when `victim.money` is zero.
    if context.zone == 640 and snow_war_open() then
        return {{player = context.killer.character_id, amount = 2000}}
    end
    -- Service region 1 (the profile default, Q-625) returns no other award, solo or in a party; only other service
    -- regions reach the ordinary transfer (Q-848), and the profile has no other region.
    return {}
end}
