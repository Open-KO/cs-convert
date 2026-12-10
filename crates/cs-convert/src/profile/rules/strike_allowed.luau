-- KOP-069 (WAR-120, WLD-110, ZON-062; Q-1604): the 51k §4.5 tile test for player strikes and harmful skills.
-- The engine applies Hostile (WAR-006) itself and asks this rule only when it holds; a nil `areas` holds no codes.
local function holds(view, code)
    for _, area in ipairs(view.areas or {}) do
        if area == code then return true end
    end
    return false
end

local function strike_allowed(attacker, target, skill)
    if holds(attacker, 9030) or holds(target, 9030) then return false end
    if target.nation == 1 and holds(target, 9031) then return false end
    if target.nation == 2 and holds(target, 9032) then return false end
    if attacker.nation == 1 and holds(attacker, 9112) then return false end
    if attacker.nation == 2 and holds(attacker, 9111) then return false end
    if target.nation == 1 and holds(attacker, 9202) then return false end
    if target.nation == 2 and holds(attacker, 9102) then return false end
    if skill and holds(target, 9034) then return false end
    return true
end

return {strike_allowed = strike_allowed}
