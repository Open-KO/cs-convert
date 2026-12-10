return {stall_item_allowed = function(character, item, instance)
    -- KOP-282: a nonzero stock item state is refused (the stock −17, sealed items included).
    return if instance.state ~= 0 then "not_allowed" else "ok"
end}
