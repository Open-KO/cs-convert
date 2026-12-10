-- KOP-061 and WLD-110. The pinned cs-script userdata spells rand as :int
-- and requires ordered endpoints. WLD-110's function accepts either order.
local function rand(rng, first, last)
    if type(rng) == "table" then return rng.rand(first, last) end
    return rng:int(math.min(first, last), math.max(first, last))
end
