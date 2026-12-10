local function skill_strike(attacker, target, effect, grade, rng, result)
    -- KOP-165. Player misses still deal the flat amount; NPC misses deal zero.
    local player_target = target.kind == "player"
    local amount = if player_target then trunc((effect.amount or 0) / 3) else 0
    if grade == "miss" then return amount end
    -- KOP-161: H0 = `base_values.attack` and A from the `ko_attack_percent` mod (MAP-493). KOP-165: a striking
    -- companion (`resists` present) uses its KOP-061 attack with A = 100 and no hand effects or groups.
    local companion = attacker.resists ~= nil
    local base_attack, attack_percent
    if companion then
        base_attack, attack_percent = npc_value(attacker, "attack"), 100
    else
        local stats = attacker.stats or attacker.template
        base_attack = (attacker.base_values or {}).attack or stats.attack or 0
        attack_percent = status_percent(attacker, "ko_attack_percent", "ko_buff_4")
    end
    local hit_power = trunc(base_attack * attack_percent / 100)
    local defence = if player_target then target.stats.defence or 0 else npc_value(target, "defence")
    local divisor = math.max(1, defence + 240)
    local base = if player_target then trunc(base_attack * attack_percent * 2 / divisor)
        else trunc(hit_power * 200 / divisor)
    local percent = (effect.percent or 100) / 100
    local kind = effect.ko_hit_kind
    local hit = if kind == 1 then trunc(base_attack * attack_percent * percent / 100) else trunc(base * percent)
    hit = math.max(0, hit)
    -- KOP-165. Type-1 and type-2 skills have different single-precision random terms.
    if kind == nil then
        hit = trunc(f32(f32(hit + f32(f32(0.3) * rand(rng, 0, hit))) + f32(0.99)))
    else
        hit = trunc(f32(f32(f32(f32(0.6) * hit) + f32(f32(0.89) * rand(rng, 0, hit))) + f32(0.99)))
    end
    if companion then return (if player_target then trunc(hit / 3) else hit) + amount end
    return basic_elements(attacker, target, player_target, hit, rng, result, true) + amount
end
