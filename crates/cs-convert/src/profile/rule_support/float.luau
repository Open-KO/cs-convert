-- KOP-164, KOP-165 and KOP-170. Round intermediate single-precision arithmetic.
local function f32(value)
    local bytes = buffer.create(4)
    buffer.writef32(bytes, 0, value)
    return buffer.readf32(bytes, 0)
end
