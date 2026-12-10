-- KOP-064. Descending rate thresholds and inclusive grade cut-offs.
local thresholds = {
    {5, 3500, 7500, 9800}, {3, 2500, 6000, 9600}, {2, 2000, 5000, 9400},
    {1.25, 1500, 4000, 9200}, {0.8, 1000, 3000, 9000}, {0.5, 800, 2500, 8000},
    {0.33, 600, 2000, 7000}, {0.2, 400, 1500, 6000}, {-math.huge, 200, 1000, 5000},
}

local function hit_grade(rate, rng)
    local roll = rand(rng, 1, 10000)
    for _, row in thresholds do
        if rate >= row[1] then
            return if roll <= row[2] then "critical" elseif roll <= row[3] then "success"
                elseif roll <= row[4] then "normal" else "miss"
        end
    end
end
