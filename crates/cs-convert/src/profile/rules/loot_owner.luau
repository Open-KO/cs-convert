-- KOP-125 (51k §3.11, ISV-140): the first listed contributor with the largest positive solo or summed party
-- damage. Count positive entries that have a player view within int(distance) <= 50 m. A tie keeps the earlier
-- entry. Without a winner the result is nil and no drop is rolled.
local LOOT_RANGE = 50

local function loot_owner(npc, total_damage, damage_list, parties)
    local totals, order, owners = {}, {}, {}
    for _, hit in damage_list or {} do
        local near = hit.distance ~= nil and trunc(hit.distance) <= LOOT_RANGE
        if hit.player ~= nil and (hit.damage or 0) > 0 and near then
            local key = if hit.party ~= nil then "party:" .. hit.party else "character:" .. hit.id
            if totals[key] == nil then
                table.insert(order, key)
                owners[key] = if hit.party ~= nil
                    then {kind = "party", id = hit.party, representative = hit.id}
                    else {kind = "character", id = hit.id}
                totals[key] = 0
            end
            totals[key] += hit.damage
        end
    end
    local owner, best = nil, 0
    for _, key in order do
        if totals[key] > best then owner, best = owners[key], totals[key] end
    end
    return owner
end

return {loot_owner = loot_owner}
