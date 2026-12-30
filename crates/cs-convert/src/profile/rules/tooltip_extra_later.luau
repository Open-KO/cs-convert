-- MAP-410A (Q-2598): the later client's sectioned tooltip. `LATER`, which the converter writes before this part for
-- that look only, gives each part's lines the look's alignment and colours; `heading` and `durability` fill the
-- header's controls (IWN-058).
local function later_heading(ctx, add)
    local heading = LATER.heading
    local number
    if ctx.kind == "shop_buy" then
        number = heading.shop_buy
    elseif ctx.kind == "shop_sell" then
        number = heading.shop_sell
    elseif ctx.worn then
        number = heading.worn
    elseif ctx.kind == "inventory" and ctx.pos then
        number = heading.areas[ctx.pos.area]
    end
    if number then add(text_id(number), {}, heading.colour, "centre") end
end

-- "<label> : c / m (p%)" with p = c × 100 / m rounded down; none without a maximum.
local function later_durability(item, add)
    local durability = LATER.durability
    local current, maximum = item.durability, item.durability_max or 0
    if current == nil or maximum <= 0 then return end
    local percent = current * 100 // maximum
    local colour = if percent < durability.below then durability.low else durability.colour
    add(durability.text, {label = raw_text(durability.label), current = current, maximum = maximum,
        percent = percent}, colour, "centre")
end

local function later_tooltip_extra(item, ctx, part)
    if part == "heading" or part == "durability" then
        local lines = {}
        local function add(text, args, colour, align)
            table.insert(lines, {text = text, args = args, colour = colour, style = "body", align = align})
        end
        if part == "heading" then later_heading(ctx, add) else later_durability(item, add) end
        return lines
    end
    local lines = tooltip_extra(item, ctx, part)
    local look = part and LATER.parts[part]
    if look then
        local rarity = look.rarity and look.rarity[item.rarity or 0]
        for _, line in lines do
            line.align = look.align
            line.colour = rarity or (look.colours and look.colours[line.colour]) or line.colour
        end
    end
    return lines
end

return {tooltip_extra = later_tooltip_extra}
