local function damage(attacker, target, action, rng)
    local result = {hp = 0, mp = 0, attacker_hp = 0, attacker_mp = 0, stun = 0}
    local grade = action.grade
    local player_target = target.kind == "player"
    if attacker.kind ~= "player" then
        if grade == "miss" then return result end
        local power = npc_value(attacker, "attack")
        if player_target then
            local base = trunc(power * 200 / math.max(1, target.stats.defence + 240))
            if base <= 0 then return result end
            local hit = trunc(0.85 * base) + trunc(0.3 * rand(rng, 0, base))
            if grade == "critical" then hit = trunc(hit * 3 / 2) end
            local raw = math.clamp(math.min(hit, trunc(2.6 * power)), 0, 1000000000)
            result.defence_wear_amount = raw
            result.hp = master_loss(target, raw)
        else
            local hit = if grade == "critical" then power else math.max(0, power - npc_value(target, "defence"))
            local ceiling = trunc(0.6 * hit)
            if ceiling >= 1 then
                result.hp = math.min(rand(rng, 0, ceiling) + trunc(0.7 * hit), 1000000000)
            end
        end
        return result
    end

    -- WLD-083 checks hostility before damage, including same-nation exceptions.
    if player_target and (target.hp == 0 or target.protected) then return result end
    local defence = if player_target then target.stats.pvp_defence else npc_value(target, "defence")
    -- KOP-065 (Q-1130): A is the held ko_buff_4 instance's percent, applied again at the strike (KOP-162).
    local scaled = attacker.stats.attack * status_percent(attacker, "ko_attack_percent", "ko_buff_4")
    local power = if player_target then trunc(scaled * 200 / 100) else trunc(scaled / 100) * 200
    local base = trunc(power / math.max(1, defence + 240))
    local hit = if grade == "miss" then 0 else trunc(0.85 * base + 0.3 * rand(rng, 0, math.max(0, base)))
    hit = basic_elements(attacker, target, player_target, hit, rng, result)
    hit = math.clamp(hit, 0, 1000000000)
    if player_target then
        local snow = wars and wars[2]
        hit = if action.kind == "strike" and server_zone(target.zone) == 111 and snow and snow.state == "open"
            then 0 else master_loss(target, hit)
    end
    result.hp = hit
    result.mp = math.clamp(result.mp, 0, 1000000000)
    result.attacker_hp = math.clamp(result.attacker_hp, 0, 1000000000)
    result.attacker_mp = math.clamp(result.attacker_mp, 0, 1000000000)
    return result
end

return {damage = damage}
