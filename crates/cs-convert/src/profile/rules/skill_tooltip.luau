-- KOP-175: the weapon texts of main column 20 (51n §1.5, the stock doubled wording kept).
local weapons = {[0]=4303, 4312, 4313, 4314, 4315, 4316, 4317, 4318, 4319,
    [10]=4304, [11]=4305, [12]=4306, [13]=4307, [21]=4308, [22]=4309, [23]=4310, [24]=4311}

local function text(id)
    return "ko.text." .. id
end

-- The item's localized name: its base row's `items.name` id (ITM-001).
local function item_name(number)
    local row = lookup("items", number - number % VARIANT_DIVISOR)
    return row and row.name
end

-- Q-2498: the control of the required level line that a skill outside the base tree adds, named by the later step
-- where the look binds it; with none the line is not written.
local LEVEL_LINE = nil
-- 51q §3: the master tree's page, whose level line counts 60 more.
local MASTER_PAGE = 8
local MASTER_LEVELS = 60

local function line(control, string, args)
    return {control = control, string = string, args = args or {}}
end

return {skill_tooltip = function(character, skill)
    local main = lookup("ko/skill_magic_main", skill.id)
    if not main then return {} end
    local mp, weapon = main.mana_cost or 0, weapons[main.weapon_family]
    -- The ladder forms show no required level.
    local ladder = character.form == 30060 or character.form == 30061
    local required = if ladder then 0 else main.required_level or 0
    local page = (main.class_page or 0) % 10
    local base_tree = page == 0
    local item = item_name(main.consumed_item or 0)
    local stone_name = item_name(stone(main) or 0)
    local lines = {}
    -- Line 0: the converted skill description; the others as SKC-016 lines with MAP-500 argument names.
    local description = skill.description or (lookup("skills", skill.id) or {}).description
    if description then table.insert(lines, line("tip_0", description)) end
    table.insert(lines, if mp == 0 then line("tip_1", text(4320)) else line("tip_1", text(4323), {value = mp}))
    table.insert(lines, line("tip_2", text(if base_tree then 4324 else 4325), {value = required}))
    table.insert(lines, if weapon then line("tip_3", text(4327), {name = {string = text(weapon)}})
        else line("tip_3", text(4328)))
    table.insert(lines, if item then line("tip_4", text(4329), {name = {string = item}}) else line("tip_4", text(4330)))
    table.insert(lines, if stone_name then line("tip_5", text(4321), {name = {string = stone_name}})
        else line("tip_5", text(4322)))
    if LEVEL_LINE and not base_tree then
        local level = if page == MASTER_PAGE and not ladder then required + MASTER_LEVELS else required
        table.insert(lines, line(LEVEL_LINE, text(4324), {value = level}))
    end
    return lines
end}
