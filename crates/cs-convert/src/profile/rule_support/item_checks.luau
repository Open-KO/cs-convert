-- KOP-121 and KOP-139 item 11: checks shared by `item_check_values`, `can_move` and `can_equip`.
-- Needs ITEM_SYSTEM (`contains`, `permits`) and LOOKUP (`lookup`). Reads only the client-side `forms` table.

local BOW_ONLY_LOOKS = {[2600] = true, [1631] = true}
local SIEGE_LOOKS = {[30010] = true, [30040] = true, [30050] = true, [30060] = true, [30061] = true}

-- KOP-121: resolve `character.form` through `forms.id` (MAP-232); a missing row or null look is no special look.
local function form_look(character)
    local form = character.form
    if form == nil then return nil end
    local row = lookup("forms", form)
    return row and row.look or nil
end

-- 51m §1.6 rule 2 with MAP-322's `classes`: 0 is anyone (empty list); 1 to 12 and 21 list the classes; any other
-- value compares the player's class code with the item's kind.
local function class_ok(character, item)
    local value = item.ko_class or 0
    if value ~= 0 and (value > 12 and value ~= 21) then
        return character.class % 100 == item.kind
    end
    return permits(item.classes, character.class)
end

-- KOP-139 item 11: clan duty 1 or 100 contributes 1, duty 2 contributes 2; party leader 64, other member 0, solo 128.
-- Default pending engine support: the item-rule character view carries no clan, so a missing `clan` counts duty 0.
local function equip_title(character)
    local clan = character.clan
    local duty = clan and clan.duty or 0
    local title = if duty == 1 or duty == 100 then 1 elseif duty == 2 then 2 else 0
    if character.party_leader then
        title += 64
    elseif not character.in_party then
        title += 128
    end
    return title
end

-- KOP-139 item 11 (Q-1109): the stock equip check's intelligence requirement. B is the base row's (column 34),
-- A the extension row's; 0 when B is 0, else B + A, with kind 230 counting A only when negative.
local function int_need(item)
    local base = item.ko_base_int or 0
    if base == 0 then return 0 end
    local addend = item.ko_ext_int or 0
    if item.kind == 230 then addend = math.min(addend, 0) end
    return base + addend
end

local function bow_only(character)
    local look = form_look(character)
    return look ~= nil and BOW_ONLY_LOOKS[look] == true
end

local function siege_form(character)
    local look = form_look(character)
    return look ~= nil and SIEGE_LOOKS[look] == true
end
