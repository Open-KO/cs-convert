-- KOP-061. Translate the engine zone ID to the stock server zone.
local function server_zone(zone)
    local row = lookup("ko/server_zone", zone)
    return if row then row.server_zone else 0
end

-- MAP-144. The converter resolves this role while retaining original server_zone values.
local function is_frontier(zone)
    return zone ~= nil and lookup("ko/frontier", zone) ~= nil
end
