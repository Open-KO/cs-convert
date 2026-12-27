-- KOP-098 (Q-1106, Q-1261): the stock client sends a player's cast at its cast clip's strike frame (51n §3.5), and its
-- spell state lasts the rest of that clip (51n §3.8).
local SIEGE_LOOKS = {[30010] = true, [30040] = true, [30050] = true, [30060] = true, [30061] = true}
local ARCHERY_KIND = 71
-- `skills.stretch_min` (KOP-040): a cast time above it stretches the cast clip to the cast time.
local STRETCH_MIN = 0.1
-- MAP-489: these instant melee skills play `ko_clip_117` whatever the weapon.
local CLIP_117_SKILLS = {[108575] = true, [208575] = true}
-- MAP-489's `skills.weapon_kinds`, in order: the first row whose hand holds one of its kinds gives the skill weapon kind.
local SKILL_WEAPON_KINDS = {
    {name = "crossbow", hand = "right", kinds = {[71] = true}},
    {name = "crossbow", hand = "left", kinds = {[71] = true}},
    {name = "two_handed", hand = "right", kinds = {[22] = true, [32] = true, [42] = true, [52] = true}},
    {name = "one_handed", hand = "right",
        kinds = {[11] = true, [12] = true, [21] = true, [31] = true, [41] = true, [43] = true, [51] = true, [110] = true}},
    {name = "one_handed", hand = "left",
        kinds = {[11] = true, [12] = true, [21] = true, [31] = true, [41] = true, [43] = true, [52] = true, [110] = true}},
}

local function hand_kind(equipment, slot)
    local row = world_item_row(world_hand(equipment, slot))
    return if row then (row.kind or 0) else 0
end

local function skill_weapon_kind(equipment)
    local hands = {right = hand_kind(equipment, SLOT_RIGHT_HAND), left = hand_kind(equipment, SLOT_LEFT_HAND)}
    for _, kind in SKILL_WEAPON_KINDS do
        if kind.kinds[hands[kind.hand]] then return kind.name end
    end
    return "none"
end

-- The caster's look L and form state: the form's look when it does not keep the caster's animations, else the
-- caster's own looks row (MAP-196); `in_form` is true in a non-siege form, where every cast clip is 4.
local function look_of(caster)
    local form = if caster.form ~= nil then lookup("forms", caster.form) else nil
    local form_look = if form then form.look else nil
    local race = lookup("races", caster.race)
    local look = if race and race.looks ~= nil then race.looks else caster.race
    if form_look ~= nil and not form.keep_animations then
        look = form_look
    end
    return look, form_look ~= nil and not SIEGE_LOOKS[form_look]
end

local function strike_row(look, clip)
    local strikes = tables["ko/cast_strike"]
    return if strikes and look ~= nil and clip ~= nil and clip >= 0 then strikes:get(look, clip) else nil
end

-- `fire_at`: the `ko/cast_strike` fraction for (L, c), or 1 without a row. c is 4 in a non-siege form; else 28 for
-- an archery skill with a kind-71 item in either hand; else main column 5. Also returns the row's `blend` (0 without a
-- row), the cast's `fire_delay` when it has a cast time (Q-2390).
local function fire_at(caster, skill, main)
    local look, in_form = look_of(caster)
    local clip
    if in_form then
        clip = 4
    else
        local equipment = caster.equipment or {}
        local archery = hand_kind(equipment, SLOT_RIGHT_HAND) == ARCHERY_KIND
            or hand_kind(equipment, SLOT_LEFT_HAND) == ARCHERY_KIND
        if main and main.first_detail_type == 2 and archery then
            clip = 28
        else
            clip = if main then main.cast_animation else nil
        end
    end
    local row = strike_row(look, clip)
    local fraction = if row and row.fraction ~= nil then row.fraction else 1
    local blend = if row and row.blend ~= nil then math.max(row.blend, 0) else 0
    return fraction, blend
end

-- The clip MAP-489's `cast_action` plays for this caster, or nil when the skill has no `cast_action` or the caster's
-- weapon gives it no row: main column 5 for a skill with a cast time (column 22 > 0); for an instant first type 1,
-- `ko_melee_<a>_<b>` (b with a two-handed weapon, a with a one-handed one, nothing otherwise) or `ko_clip_117`. In a
-- non-siege form every bound action plays clip 4.
local function action_clip(caster, skill, main, in_form)
    if not main then return nil end
    local instant = (main.cast_time or 0) == 0
    if (main.cast_animation or -1) >= 0 and not instant then
        if in_form then return 4 end
        if main.first_detail_type == 2 and skill_weapon_kind(caster.equipment or {}) == "crossbow" then return 28 end
        return main.cast_animation
    end
    if main.first_detail_type ~= 1 or not instant then return nil end
    if in_form then return 4 end
    if CLIP_117_SKILLS[skill.id] then return 117 end
    local melee = lookup("ko/skill_magic_1", skill.id)
    if not melee then return nil end
    local weapon = skill_weapon_kind(caster.equipment or {})
    if weapon == "two_handed" then return melee.animation_two_hand end
    if weapon == "one_handed" then return melee.animation_one_hand end
    return nil
end

-- `action_time` (SKS-034): the rest of the cast action after fire. S is the row's `span`, or the cast time T above
-- `skills.stretch_min`; it is S × (1 - `fire_at`) for a cast with a cast time and the row's `blend` + S for an instant
-- cast (Q-2390); 0 without a `cast_action` or a row.
local function action_time(caster, skill, main, fire)
    local look, in_form = look_of(caster)
    local row = strike_row(look, action_clip(caster, skill, main, in_form))
    if not row or row.span == nil then return 0 end
    local cast_time = skill.cast_time or 0
    local span = if cast_time > STRETCH_MIN then cast_time else row.span
    local blend = if row.blend ~= nil then math.max(row.blend, 0) else 0
    return if cast_time > 0 then span * (1 - fire) else blend + span
end

return {skill_timing = function(caster, skill)
    -- KOP-173, KOP-092 and KOP-040. NPC spells land without a cast delay, and have no strike point or action time.
    if caster.kind ~= "player" then
        return {cast_time=0, cooldown=skill.cooldown}
    end
    local main = lookup("ko/skill_magic_main", skill.id)
    local fire, blend = fire_at(caster, skill, main)
    -- Q-2390: a cast with a cast time fires its clip's blend-in later; an instant skill has no delay.
    local fire_delay = if (skill.cast_time or 0) > 0 then blend else 0
    return {
        cast_time=skill.cast_time,
        cooldown=skill.cooldown,
        fire_at=fire,
        fire_delay=fire_delay,
        action_time=action_time(caster, skill, main, fire),
    }
end}
