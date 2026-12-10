return {relation = function(a, b)
    -- KOP-173 and KOP-174. Use the entity nations.
    if a.id ~= nil and a.id == b.id then return "self" end
    local nation_a = a.nation
    local nation_b = b.nation
    return if nation_a == nation_b then "friend" else "enemy"
end}
