local function damage_roll(attacker, target, rng, raw)
    local grade = rules.hit_chance(attacker, target, {kind = "strike", action = 0}, rng)
    local result = rules.damage(attacker, target, {kind = "strike", grade = grade, action = 0}, rng)
    return if raw then result.defence_wear_amount or 0 else result.hp
end

local function distance_squared(first, second)
    -- WLD-110 positions may be views with named coordinates or coordinate lists.
    local a, b = first.position, second.position
    local dx = (a.x or a[1]) - (b.x or b[1])
    local dz = (a.z or a[3]) - (b.z or b[3])
    return dx * dx + dz * dz
end

return {retarget = function(npc, current_target, attacker, rng)
    if attacker.kind ~= current_target.kind
        and (attacker.kind == "player" or current_target.kind == "player") then return "switch" end
    if attacker.kind ~= "player" then
        local origin = npc.position
        local height = origin.y or origin[2]
        local function distance(candidate)
            return trunc(math.sqrt(distance_squared(npc, candidate) + height * height))
        end
        return if distance(attacker) < distance(current_target) then "keep" else "switch"
    end
    local roll = rand(rng, 0, 100)
    if roll < 50 then
        -- KOP-069. Roll the current target first, then the attacker, against the NPC.
        local current = damage_roll(current_target, npc, rng)
        return if damage_roll(attacker, npc, rng) >= current then "switch" else "keep"
    elseif roll < 80 then
        -- KOP-069. Compare horizontal distances; a tie switches.
        return if distance_squared(npc, current_target) < distance_squared(npc, attacker) then "keep" else "switch"
    elseif roll < 95 then
        -- KOP-069. Compare this NPC's fresh damage against the two targets in order.
        local current = damage_roll(npc, current_target, rng, true)
        return if damage_roll(npc, attacker, rng, true) >= current then "switch" else "keep"
    end
    -- KOP-069. The top rolls always switch.
    return "switch"
end}
