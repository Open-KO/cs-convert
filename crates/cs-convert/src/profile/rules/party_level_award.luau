return {party_level_award = function(subject, members)
    -- KOP-216 (51k §3.11 (1), NQS-071; Q-1667): a beginner helper (state bit 16, `entities.quest_state_bits`) who
    -- gains a level that awards stat points gives every other member that is alive, not a beginner, level 35 or
    -- higher and within 50 m (distance truncated) manner points: 1 for a new level of 1 – 20, 2 for 21 – 30, 3 for
    -- 31 – 40, none above. Each is sent the manner-point message, text 6101.
    local awards = {}
    local function beginner(bits)
        return math.floor(bits / 65536) % 2 == 1
    end
    if not subject.awards_stat_points or not beginner(subject.state_bits) then
        return awards
    end
    local amount
    if subject.level <= 20 then
        amount = 1
    elseif subject.level <= 30 then
        amount = 2
    elseif subject.level <= 40 then
        amount = 3
    else
        return awards
    end
    for _, member in members do
        if #awards >= 8 then break end
        if member.alive and not beginner(member.state_bits) and member.level >= 35
            and member.distance ~= nil and trunc(member.distance) <= 50 then
            table.insert(awards, {member = member.id, stat = "manner", amount = amount, message = "ko.text.6101"})
        end
    end
    return awards
end}
