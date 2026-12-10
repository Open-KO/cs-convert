-- KOP-175 and KOP-176. The raw client columns supply stones and transformation gates.
local stones = {379059000, 379060000, 379061000, 379062000}
local gem = 379091000
-- MAP-232's five siege looks (two of them ladders) and KOP-121's two bow looks.
local siege_looks = {[30010]=true, [30040]=true, [30050]=true, [30060]=true, [30061]=true}
local bow_looks = {[2600]=true, [1631]=true}
-- KOP-100 slots in the stock client's mending order: head, upper, lower, feet, hands.
local mending_slots = {"head", "upper", "lower", "feet", "hands"}
local SEALED = 4 -- MAP-405

local function stone(main)
    local group = main and main.requirement or 0
    return stones[group], group
end

local function carried(character, item)
    local counts = character.carried_counts or {}
    return counts[item] or counts[tostring(item)] or 0
end

local function nation_mismatch(character, form)
    return form and (form.nation or 0) ~= 0 and form.nation ~= character.nation
end

local function mending(skill)
    return skill.id >= 490215 and skill.id <= 490217
end

-- A worn broken sale-type-2 item that is not sealed (KOP-176, SKC-040).
local function mendable(character)
    local equipment = character.equipment or {}
    for _, slot in mending_slots do
        local item = equipment[slot]
        if item and item.durability == 0 and item.ko_sale == 2 and item.state ~= SEALED then return true end
    end
    return false
end

-- The look of the active form; nil when untransformed.
local function form_look(character)
    if character.form == nil then return nil end
    local row = lookup("forms", character.form)
    return row and row.look or 0
end

local function unique_target(skill, target)
    if (skill.id ~= 112771 and skill.id ~= 212771) or not target or target.kind == "player" then
        return false
    end
    -- KOP-176 and MAP-252: an NPC whose stock type is 3.
    return (target.template or {}).type == 3
end
