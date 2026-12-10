-- KOP-126 steps 1, 3 and 4: walk half-open bands, including zero-width bands.
local function band(row, count, column, roll)
    local upper = 0
    for i = 1, count do
        upper += row[column(i)] or 0
        if roll < upper then return i end
    end
    return nil
end

-- 51p §4.4: weapon A precedes the class roll.
local function weapon_a(rng)
    local roll = rand(rng, 1, 10000)
    return band({700, 700, 700, 700, 700, 2000, 1000, 2000, 1500}, 9, function(i) return i end, roll - 1)
end

local function weapon(rng, class, a)
    local b = if rand(rng, 1, 10000) < 5000 then 10000 else 50000
    local c = if rand(rng, 1, 10000) < 5000 then 0 else 5000000
    return 100000000 + class * 100000 + a * 10000000 + b + c
end

-- KOP-126 step 5: the armour A/B bands depend on the owner's nation.
local function armour(rng, class, nation)
    local a, b = 0, 0
    if nation == 1 then
        local roll = rand(rng, 0, 10000)
        if roll < 2000 then
            b = 10000
        elseif roll < 4000 then
            a, b = 40000000, 20000
        elseif roll < 6000 then
            a, b = 60000000, 30000
        else
            a, b = 80000000, if rand(rng, 0, 10000) < 5000 then 20000 else 40000
        end
    elseif nation == 2 then
        local roll = rand(rng, 0, 10000)
        local second = rand(rng, 0, 10000)
        if roll < 3300 then
            b = if second < 3333 then 110000 elseif second < 6666 then 120000 else 130000
        else
            a = if roll < 5600 then 40000000 elseif roll < 7800 then 60000000 else 80000000
            b = if second < 5000 then 120000 else 130000
        end
    end
    local c = math.min(5, 1 + trunc(rand(rng, 0, 10000) / 2000)) * 1000
    return 200000000 + class * 1000000 + a + b + c
end

-- KOP-126 step 5: accessory components are independent.
local function accessory(rng)
    local a = math.min(4, 1 + trunc(rand(rng, 0, 10000) / 2500)) * 10000000
    local b = if rand(rng, 1, 10000) < 5000 then 110000 else 150000
    return 300000000 + a + b
end

local function produce_item(code, npc, owner, rng)
    if not owner or code < 1 or code > 9 then return nil end
    local family_roll = rand(rng, 1, 10000)
    local family = if family_roll <= 4000 then 1 elseif family_roll <= 8000 then 2 else 3

    local grade_roll = rand(rng, 1, 1000)
    local grade_row = lookup("ko/make_grade", code)
    if not grade_row then return nil end
    local grade = band(grade_row, 9, function(i) return "grade_" .. i end, grade_roll)
    if not grade then return nil end

    local first_a = if family == 1 then weapon_a(rng) else nil
    -- KOP-126 step 3: weapons and armour look up the NPC's ten-level band.
    local class = nil
    if family ~= 3 then
        local roll = rand(rng, 0, 1000)
        local row = lookup(if family == 1 then "ko/make_weapon" else "ko/make_defensive", trunc(npc.level / 10))
        if not row then return nil end
        class = band(row, if family == 1 then 12 else 7, function(i) return "class_" .. i end, roll)
        if not class then return nil end
    end

    local function components(a)
        if family == 1 then return weapon(rng, class, a or weapon_a(rng)) end
        -- ISV-140: the tagged owner carries its nation (the representative's for a party).
        if family == 2 then return armour(rng, class, owner.nation) end
        return accessory(rng)
    end
    local first = components(first_a)

    -- KOP-126 step 4: use the five-level band; an unmatched roll gives code zero.
    local roll = rand(rng, 0, 1000)
    local row = lookup("ko/make_code", trunc(npc.level / 5))
    if not row then return nil end
    local columns = {"rare", "magic", "general"}
    local kind = band(row, 3, function(i) return columns[i] end, roll)
    local suffix = 0
    if kind then
        suffix = if family == 3 then rand(rng, 0, 10)
            elseif kind == 3 then 5
            elseif kind == 1 then rand(rng, if family == 1 then 16 else 12, 24)
            else rand(rng, 6, if family == 1 then 15 else 11)
    end

    -- KOP-126 step 5: a number exists when it has a MAP-261 `ko/item_combat` row and resolves under ITM-001/002:
    -- an exact base row, or a variant row of its base's variant set. A base row alone does not establish a variant.
    local function exists(number)
        if not lookup("ko/item_combat", number) then return false end
        if lookup("items", number) then return true end
        local base_row = lookup("items", number - number % VARIANT_DIVISOR)
        local variant_set = base_row and base_row.variant_set
        return variant_set ~= nil
            and lookup("item_variants", variant_set * VARIANT_DIVISOR + number % VARIANT_DIVISOR) ~= nil
    end

    -- `discard` tests the first number only; `redraw` redraws the applicable components, up to 32 numbers.
    local attempts = if PRODUCTION_UNKNOWN == 1 then 1 else PRODUCTION_ATTEMPTS
    for attempt = 1, attempts do
        local number = (if attempt == 1 then first else components(nil)) + suffix * 10 + grade
        if exists(number) then return number end
    end
    return nil
end

return {produce_item = produce_item}
