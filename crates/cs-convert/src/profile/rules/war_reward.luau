return {war_reward = function(war, character, outcome, decided_by, tally)
    local points, money = 0, 0
    -- KOP-340 (Q-787): the temple wars 5 and 6 give one converted item to a character online, alive and in zone 550
    -- when the waves are cleared; every other temple reward is empty.
    local temple_item = if war.id == 5 then 379155000 elseif war.id == 6 then 379156000 else nil
    if temple_item ~= nil then
        local present = character.online and (character.hp or 0) > 0 and character.zone == 550
        if outcome == "cleared" and present then
            return {points = 0, money = 0, items = {{item = temple_item, count = 1, unless_held = false}}}
        end
        return {points = 0, money = 0, items = {}}
    end
    if war.id == 1 and outcome == "won" and character.online then
        -- KOP-230: a winner in a converted zone whose original server number is 100 – 199 gets 500 points as its
        -- nation's ruler, else 300 as a commander.
        local zone = server_zone(character.zone)
        if zone >= 100 and zone <= 199 then
            points = if character.is_ruler then 500 elseif character.commander then 300 else 0
        end
        -- KOP-228: a lever capture pays 5,000 coins to the winners standing in their own homeland.
        if decided_by == "captures" and character.in_own_home then money = 5000 end
    end
    return {points = points, money = money, items = {}}
end}
