return {clan_tier = function(clan)
    -- KOP-202 (stated default, §17.1 Q1): ranking places 1 – 5 (KOP-206) with at least 20 members are royal, tier
    -- 13 − place; else 20 members are accredited, tier 8 − grade; else 10 members, or a clan already of tier 2 or
    -- above (a script's PROMOTE_KNIGHT stays, Q-2213), are training (2); else plain (1).
    local members, place = clan.members, clan.ranking
    if members >= 20 and place >= 1 and place <= 5 then return 13 - place end
    if members >= 20 then return 8 - clan.grade end
    if members >= 10 or clan.tier >= 2 then return 2 end
    return 1
end}
