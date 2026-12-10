return {warp_home = function(character, rng)
    local zone = server_zone(character.zone)
    local point = character.home.bind
    local fixed = false
    if not point then
        if zone == 1 and character.nation == 2 then
            point = {zone = character.zone, x = 177, z = -923}
        elseif zone == 2 and character.nation == 1 then
            point = {zone = character.zone, x = 852, z = -164}
        elseif zone == 101 or zone == 201 then
            local row = lookup("ko/skill_home", character.nation)
            if row then
                fixed = zone == 201
                point = {zone = character.zone, x = if fixed then row.free_x else row.battle_x,
                    z = -(if fixed then row.free_z else row.battle_z)}
            end
        end
    end
    point = point or character.home.start
    local x, z = point.x, point.z
    if not fixed then
        local function spread(stock)
            local q = rand(rng, 0, 400) / 100
            return trunc(10 * stock + q + (if q < 2.5 then 1.5 else 0)) / 10
        end
        x = spread(x)
        z = -spread(-z)
    end
    -- The landing height is left to the engine (y is optional), which places the character on the ground there.
    return {zone = point.zone, point = {x = x, z = z}}
end}
