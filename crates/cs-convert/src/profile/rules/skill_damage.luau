-- KOP-170: skills that never stun a player.
local NO_STUN = {[109743]=true, [109756]=true, [110743]=true, [110756]=true,
    [209743]=true, [209756]=true, [210743]=true, [210756]=true}

-- KOP-170 on a player: the stock client rows decide; a missing row gives no stun and no roll.
local function player_stun(target, skill, rng)
    local id = skill.id
    local main, magic = lookup("ko/skill_magic_main", id), lookup("ko/skill_magic_3", id)
    if not main or not magic or magic.element ~= 3 or NO_STUN[id] then return 0 end
    local p
    if id == 106820 or id == 206820 then
        p = 50
    else
        local r = target.stats.res_lightning or 0
        -- The fractional power has no real value below zero: consume the roll and give no stun.
        if r < 0 then rand(rng, 0, 100); return 0 end
        local int = (target.stats.int or 0) + (target.stats.int_bonus or 0)
        local numerator = f32((main.skill_level or 0) * 3 + int + 1)
        local denominator = f32(f32(f32(r) ^ f32(1.2)) + 30)
        p = trunc(f32(f32(numerator / denominator) * 10))
    end
    return if rand(rng, 0, 100) < p then 3 else 0
end

-- KOP-170 on an NPC: an initial harmful HP spell of element 3, once per surviving target that can faint
-- (WLD-075: not an object) and is not already fainting.
local function npc_stun(target, effect, loss, rng)
    if effect.element ~= 3 or effect.stat == "mp" then return 0 end
    local template = target.template or {}
    if template.object or target.state == "fainting" or target.state == "dead" then return 0 end
    if target.hp ~= nil and loss >= target.hp then return 0 end
    return if rand(rng, 1, 100) < 50 - trunc(40 * npc_value(target, "res_lightning") / 80) then 2 else 0
end

return {skill_damage = function(caster, target, skill, effect, grade, power, rng)
    local result = {hp=0, mp=0, attacker_hp=0, attacker_mp=0, stun=0}
    if effect.kind == "strike" then
        -- KOP-165: weapon hits never stun (KOP-065).
        result.hp = skill_strike(caster, target, effect, grade, rng, result)
    else
        -- KOP-164: spell grading is inside the NPC-caster branch of the spell formula.
        local loss = spell_loss(caster, target, effect, math.min(0, effect.amount or 0), false, rng)
        -- KOP-227: in zone 640 (stock 111) while war 2 is open, skill 490077's initial HP hit is 10 before HP passives.
        local snow = wars and wars[2]
        if skill.id == 490077 and effect.stat ~= "mp" and server_zone(caster.zone) == 111 and snow
            and snow.state == "open" then
            loss = 10
        end
        result[if effect.stat == "mp" then "mp" else "hp"] = loss
        if target.kind == "player" then
            result.stun = player_stun(target, skill, rng)
        elseif caster.kind == "player" then
            result.stun = npc_stun(target, effect, loss, rng)
        end
    end
    for _, key in {"hp", "mp", "attacker_hp", "attacker_mp"} do
        result[key] = math.clamp(result[key], 0, 1000000000)
    end
    return result
end}
