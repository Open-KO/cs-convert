-- KOP-069 (WLD-083, WLD-111): basic strikes on NPCs.
local function npc_strike_allowed(player, npc)
    local template = npc.template or {}
    -- WLD-083's template checks, including the converter's peaceful-townsfolk setting.
    if template.attackable == false then return false end
    local zone = server_zone(npc.zone)
    local kind, nation = template.type or 0, template.nation or 0
    if nation ~= 0 and (zone == 21 or zone == 31 or (zone >= 50 and zone <= 59)) then return false end
    if kind == 150 and is_frontier(npc.zone) then return false end
    -- The profile schedules no roast battle.
    if kind == 154 then return false end
    -- Server zone 30 needs siege phase 3 (and type 64 in siege mode 1); until KOP-236 supplies the phases, refuse.
    if zone == 30 then return false end
    return true
end

return {npc_strike_allowed = npc_strike_allowed}
