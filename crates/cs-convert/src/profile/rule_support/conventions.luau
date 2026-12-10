-- KOP-061. Integer conversion and division truncate toward zero.
local function trunc(value)
    return if value < 0 then math.ceil(value) else math.floor(value)
end
