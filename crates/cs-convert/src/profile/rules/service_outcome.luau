local function service_outcome(service, recipe, inputs, character, rng)
    -- KOP-128, KOP-129: the service availability gate is also required before preview or payment.
    if not SERVICES_ENABLED then return {success = false} end
    -- KOP-128: MAP-421 stores nGenRate multiplied by 100.
    if service.key == "ko_upgrade" then
        local divisor = rand(rng, 9000, 10000)
        return {success = rand(rng, 0, divisor - 1) < recipe.chance / 100}
    end
    -- KOP-128 and KOP-139: compounds keep the fixed 0..9999 roll.
    if service.key == "ko_compound" then
        return {success = rand(rng, 0, 9999) < recipe.chance / 100}
    end
    -- KOP-128: other services use the ISV-140 default roll.
    return {success = rand(rng, 1, 1000000) <= recipe.chance}
end

return {service_outcome = service_outcome}
