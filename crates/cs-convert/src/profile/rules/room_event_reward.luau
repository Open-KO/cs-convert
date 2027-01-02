return {room_event_reward = function(event, character, outcome, bracket, tally)
    if event.id == 1 then
        -- KOP-347: a win gives 10 % of the level's experience requirement, a loss or a draw 5 %; above level 60 the win
        -- falls by 0.5 points per level and the loss by half of that. The experience passes no gain rule.
        local above = math.max((character.level or 0) - 60, 0)
        local percent = if outcome == "won" then 10 - 0.5 * above else 5 - 0.25 * above
        return {
            points = 0,
            money = 0,
            items = {},
            experience = 0,
            -- Q-2703: the percent keeps its fraction; ROM-031 rounds only the experience amount down.
            experience_percent = math.max(percent, 0),
            plain = true,
        }
    end
    if event.id == 2 and outcome == "won" then
        -- KOP-352: each winner gets 100 national points; losers get nothing.
        return {points = 100, money = 0, items = {}, experience = 0, experience_percent = 0, plain = false}
    end
    -- KOP-353 (Q-2658): when a squad's boss falls, every member gets one of its proof.
    local proof = if event.id == 3 then 910117000
        elseif event.id == 4 then 910135000
        elseif event.id == 5 then 910136000
        else nil
    if proof ~= nil and outcome == "won" then
        return {
            points = 0,
            money = 0,
            items = {{item = proof, count = 1, unless_held = false}},
            experience = 0,
            experience_percent = 0,
            plain = false,
        }
    end
    return {points = 0, money = 0, items = {}, experience = 0, experience_percent = 0, plain = false}
end}
