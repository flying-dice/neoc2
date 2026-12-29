local native = require("@self/native")
-- State and callback lifetime belong to Luau. No native object crosses v1.
local function new()
    local value = 0
    return {
        advance = function(callback: (number) -> ())
            value = native.increment(value)
            callback(value)
        end,
    }
end
return { new = new }
