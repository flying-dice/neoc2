local native = require("@self/native")
-- The callback stays in Luau. The counter belongs to the native module.
local function new()
    local counter = native.new()
    return {
        advance = function(callback: (number) -> ())
            callback(counter:advance())
        end,
        close = function()
            counter:close()
        end,
    }
end
return { new = new }
