return {status_repeat = function(target, held, new, area)
    -- KOP-169 (SKS-056): `held` lists the same-slot holders; `new.relation` gives friendliness, `area` the shape.
    local friendly = new.relation == "self" or new.relation == "friend"
    if new.slot == 100 or new.slot == 200 then
        return if new.slot == 100 and not area and friendly and #held > 0 then "refuse" else "separate"
    end
    if target.kind ~= "player" then return "replace" end
    if area then
        for _, instance in held do
            if instance.beneficial then return "refuse" end
        end
    elseif friendly and #held > 0 then
        return "refuse"
    end
    return "replace"
end}
