return {class_change_offer = function(character)
    -- KOP-172. Level is tested before the specialty/master class.
    if character.level < 10 then return {kind="too_low", classes={}} end
    if character.class % 100 > 4 then return {kind="none", classes={}} end
    -- KOP-172 and MAP-503: the package build guarantees each base class's one offered specialty.
    local changes = tables.class_changes
    local first = character.class - character.class % 100 + 5
    if changes then
        for candidate = first, first + 7 do
            local row = changes:get(character.class, candidate)
            if row and row.offered then return {kind="offer", classes={candidate}} end
        end
    end
    return {kind="none", classes={}}
end}
