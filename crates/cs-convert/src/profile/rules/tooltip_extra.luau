-- KOP-127 (client): MAP-410's `rule = true` rows. `part` names the 51m §3.4.3 line the row stands for (Q-1038,
-- Q-1041); "line25" is the set block of 51m §3.4.5. Each part reads the raw `ko/item_org` and `ko/item_ext` rows.

local WHITE, RED, GREEN, BLUE = 0xFFFFFFFF, 0xFFFF3C3C, 0xFF80FF00, 0xFF8080FF
local DARK_YELLOW, LEMON, GREY = 0xFFCDC300, 0xFFEAF50C, 0xFF969696
local MAX_LINES = 256

-- KOP-100's slot keys give 51m's mask bits; sets share the shoulder and upper-body bit.
local set_bits = {right_ear=0, head=1, left_ear=2, neck=3, upper=4, shoulder=4, right_hand=5,
    belt=6, left_hand=7, right_ring=8, lower=9, left_ring=10, hands=11, feet=12}

-- 51m §3.4.5 display order as (index into `ko/set_bonuses.bonuses`, text number); the array keeps source
-- columns 3 to 16, so source column c is index c - 2 in Luau's 1-based arrays.
local bonus_lines = {{2, 4519}, {3, 4522}, {4, 4521}, {5, 4802}, {6, 4518}, {7, 4520}, {8, 4517},
    {9, 4548}, {10, 4549}, {11, 4547}, {13, 4550}, {12, 4551}, {14, 4546}, {1, 4526}}

-- 51m §3.4.3 lines 14 to 17: (extension column, text number) in display order.
local column_lines = {
    line14 = {{"dagger_defence", 4530}, {"sword_defence", 4532}, {"club_defence", 4529}, {"axe_defence", 4528},
        {"spear_defence", 4531}, {"arrow_defence", 4527}},
    line15 = {{"fire_damage", 4508}, {"ice_damage", 4509}, {"lightning_damage", 4510}, {"poison_damage", 4511},
        {"health_drain", 4512}, {"mana_damage", 4513}, {"mana_drain", 4514}},
    -- Columns 31, 32, 36, 33, 37, 34, 35.
    line16 = {{"bonus_strength", 4521}, {"bonus_stamina", 4802}, {"bonus_health", 4519},
        {"bonus_dexterity", 4518}, {"bonus_mana", 4522}, {"bonus_intelligence", 4520},
        {"bonus_magic_power", 4517}},
    line17 = {{"fire_resistance", 4548}, {"ice_resistance", 4549}, {"lightning_resistance", 4547},
        {"magic_resistance", 4550}, {"poison_resistance", 4551}, {"curse_resistance", 4546}},
}

-- Line 20: the title for a single bit (51m §3.4.3).
local title_texts = {[1] = 6800, [2] = 6813, [4] = 6802, [8] = 6803, [16] = 6804, [32] = 6805, [64] = 6806,
    [128] = 6807}

-- Line 21: (statistic, requirement column of both tables, text number) in stock order.
local requirements = {{"str", "required_strength", 4544}, {"sta", "required_stamina", 4543},
    {"dex", "required_dexterity", 4538}, {"int", "required_intelligence", 4540},
    {"cha", "required_magic_power", 4537}}

-- KOP-010: the extension tables (51g §2.7) number 0 to 42; `ko/item_ext` keys a row by its table in the high
-- 32 bits and its extension key (extension column 1) in the low ones.
local EXTENSION_TABLES = 43
local EXT_KEY_SPAN = 4294967296

-- Line 19 compares the player's rank, which is 0 for everyone (Q-271).
local PLAYER_RANK = 0

local function text_id(number)
    return "ko.text." .. number
end

-- A stock text the line fills into its `%s` (51m §3.4.3 lines 19 to 21), from the raw text table.
local function raw_text(number)
    local row = lookup("ko/texts", number)
    return row and row.text or ""
end

local function first_digit(value)
    while value >= 10 do value = value // 10 end
    return value
end

-- The item's base row and its extension row; an absent extension row reads as zeros.
local function raw_rows(item)
    local org = lookup("ko/item_org", item.base)
    if not org then return nil, nil end
    local set = org.extension_table or EXTENSION_TABLES
    local key = item.id % VARIANT_DIVISOR
    local ext = if set < EXTENSION_TABLES then lookup("ko/item_ext", set * EXT_KEY_SPAN + key) else nil
    return org, ext or {extension_id = key}
end

local function value(row, column)
    return row[column] or 0
end

local function set_block(item, ctx, add)
    local set = item.ko_race or 0
    if not ctx.worn or set <= 100 then return end
    local player = ctx.player or {}

    -- 51m §3.4.5 steps 1 and 3: the slot mask of worn pieces of set S, and the worn wear positions.
    local mask, worn_positions = 0, {}
    for key, piece in player.equipment or {} do
        if (piece.ko_race or 0) == set then
            local bit = set_bits[key]
            if bit then mask = bit32.bor(mask, bit32.lshift(1, bit)) end
            worn_positions[(piece.ko_wear or 0) % 100] = true
        end
    end

    -- Step 2: bonus lines for each nonzero value, then the set name; nothing without a row for the mask.
    local row = lookup("ko/set_bonuses", set * 10000 + mask)
    if row then
        local bonuses = row.bonuses or {}
        for _, line in bonus_lines do
            local amount = bonuses[line[1]] or 0
            if amount ~= 0 then add(text_id(line[2]), {value = amount}, GREEN, "left") end
        end
        add(row.name, {}, DARK_YELLOW, "centre")
    end

    -- Step 3: one line per wear position, named after its lowest-keyed piece; lemon when worn.
    local pieces = tables["ko/set_pieces"]
    if pieces then
        for index = 0, 99 do
            local piece = pieces:get(set * 100 + index)
            if not piece then break end
            local base = lookup("items", piece.base)
            if base and base.name then
                local args = if piece.selfname then {selfname = player.name or ""} else {}
                add(base.name, args, if worn_positions[piece.wear] then LEMON else GREY, "centre")
            end
        end
    end
end

-- 51m §3.4.3 lines 6 and 7 are not shown for wear position 20 or extension tables 22 and 42.
local function weapon_line(org)
    local table_index = value(org, "extension_table")
    return value(org, "wear_position") ~= 20 and table_index ~= 22 and table_index ~= 42
end

local function attack_speed(t)
    if t >= 0 and t <= 89 then return 4505 end
    if t >= 90 and t <= 110 then return 4502 end
    if t >= 111 and t <= 130 then return 4503 end
    if t >= 131 and t <= 150 then return 4504 end
    return 4506
end

-- Line 21: the shown requirements. The text-4554 suffix follows any negative adjustment on ext kinds 4, 5, 11
-- and 12; mage armour (kind 230) counts its intelligence adjustment only when negative on an extension key above 100.
local function requirement_lines(org, ext, player, add)
    local kind = value(ext, "variant_kind")
    local reduced = false
    if kind == 4 or kind == 5 or kind == 11 or kind == 12 then
        for _, requirement in requirements do
            if value(ext, requirement[2]) < 0 then reduced = true end
        end
    end
    local suffix = if reduced then raw_text(4554) else ""
    local stats = player.base_stats or player.stats or {}
    for _, requirement in requirements do
        local stat, column, number = requirement[1], requirement[2], requirement[3]
        local base, adjustment = value(org, column), value(ext, column)
        if base ~= 0 and base + adjustment > 0 then
            local shown = base + adjustment
            if stat == "int" and value(org, "item_kind") == 230
                and not (value(ext, "extension_id") > 100 and adjustment < 0) then
                shown = base
            end
            local colour = if (stats[stat] or 0) >= shown then WHITE else RED
            add(text_id(number), {value = shown, reduce = suffix}, colour, "left")
        end
    end
end

-- Line 24: (set column, text number) for the costume's nonzero values, in stock order.
local costume_values = {{"gold_percent", 9600}, {"experience_percent", 9601}, {"health", 9602},
    {"armour_class", 9603}, {"bonus", 9604}}

local function line(part, item, ctx, add)
    local org, ext = raw_rows(item)
    if not org then return end
    local kind = value(ext, "variant_kind")
    if part == "line6" then
        local attack = value(org, "damage") + value(ext, "damage")
        if attack ~= 0 and weapon_line(org) then add(text_id(4525), {value = attack}, WHITE, "left") end
    elseif part == "line7" then
        local t = value(org, "attack_interval") * value(ext, "attack_interval_percent") / 100
        if t ~= 0 and weapon_line(org) then add(text_id(attack_speed(t)), {}, WHITE, "left") end
    elseif part == "line9" then
        local rate = value(ext, "hit_rate")
        if rate ~= 0 then add(text_id(4534), {value = rate}, WHITE, "left") end
    elseif part == "line10" then
        local rate = value(ext, "evasion_rate")
        if rate ~= 0 then add(text_id(4515), {value = rate}, WHITE, "left") end
    elseif part == "line11" then
        local weight = value(org, "weight")
        if weight ~= 0 then add(text_id(4553), {value = weight * 0.1}, WHITE, "left") end
    elseif column_lines[part] then
        for _, entry in column_lines[part] do
            local amount = value(ext, entry[1])
            if amount ~= 0 then add(text_id(entry[2]), {value = amount}, GREEN, "left") end
        end
    elseif part == "line19" then
        -- The only linked record the rule's inputs show is a sealed character's (IWN-051's `sealed_*` fields).
        local rank = value(org, "rank") + value(ext, "rank")
        if rank >= 1 and rank <= 99 and ctx.sealed_name == nil then
            local title = if rank == 1 then raw_text(6804) else tostring(rank)
            add(text_id(4559), {title = title}, if PLAYER_RANK >= rank then WHITE else RED, "left")
        end
    elseif part == "line20" then
        local bits = value(org, "title") + value(ext, "title")
        if bits > 0 then
            local number = title_texts[bits]
            local title = if number then raw_text(number) else ""
            local shared = bit32.band(equip_title(ctx.player or {}), bits) ~= 0
            add(text_id(4545), {title = title}, if shared then WHITE else RED, "left")
        end
    elseif part == "line21" then
        requirement_lines(org, ext, ctx.player or {}, add)
    elseif part == "line22" then
        local repel = value(ext, "physical_repel")
        if repel > 0 then add(text_id(4555), {value = repel}, GREEN, "left") end
    elseif part == "line23" then
        local row = if item.id == 330112146 then lookup("ko/set_item", item.id) else nil
        if row and value(row, "selector_a") == 0 then
            add(text_id(4591), {value = value(row, "value_a")}, GREEN, "left")
        end
    elseif part == "line24" then
        local row = if kind == 8 then lookup("ko/set_item", item.id) else nil
        if row then
            for _, entry in costume_values do
                local amount = value(row, entry[1])
                if amount ~= 0 then add(text_id(entry[2]), {value = amount}, GREEN, "left") end
            end
            local a, b = value(row, "selector_a"), value(row, "selector_b")
            if a >= 1 and a <= 4 then add(text_id(9604 + a), {value = value(row, "value_a")}, GREEN, "left") end
            if b >= 1 and b <= 4 then add(text_id(9608 + b), {value = value(row, "value_b")}, GREEN, "left") end
        end
    elseif part == "line28" then
        local digit = first_digit(value(ext, "owning_base_item"))
        local skill = value(ext, "skill_or_grade")
        if (digit == 2 or (digit == 3 and (kind == 4 or kind == 6 or kind == 12)))
            and lookup("ko/skill_magic_main", skill) then
            local row = lookup("skills", skill)
            add(row and row.name or "", {}, BLUE, "centre")
        end
    elseif part == "line35" then
        -- Grade 4 of line 35; the other grades are plain rows.
        local grade = value(ext, "grade_addend") + value(org, "grade")
        if (kind == 5 or kind == 11) and grade == 4 then
            add(text_id(if value(ext, "extension_id") > 10 then 4582 else 4564), {}, GREEN, "left")
        end
    end
end

local function tooltip_extra(item, ctx, part)
    local lines = {}
    local function add(text, args, colour, align)
        if #lines < MAX_LINES then
            table.insert(lines, {text = text, args = args, colour = colour, style = "body", align = align})
        end
    end
    if part == "line25" then
        set_block(item, ctx, add)
    elseif part then
        line(part, item, ctx, add)
    end
    return lines
end

return {tooltip_extra = tooltip_extra}
