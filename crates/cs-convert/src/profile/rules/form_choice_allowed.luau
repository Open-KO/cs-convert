return {form_choice_allowed = function(character, row)
    -- KOP-310: the stock client's three cases on `ko.disguise.flag` (default 1).
    if row.tag == 1 then return true end
    if row.tag == 2 then return DISGUISE_FLAG == 0 end
    if row.tag == 3 then return DISGUISE_FLAG == 1 or DISGUISE_FLAG == 2 end
    return false
end}
