-- Not in measure.py: Lute 1.0.0 hangs in this, or loses an argument.
local function time(name, work) local start = os.clock() work() print(name, (os.clock() - start) * 1000) end
-- Lute gives the arguments in front of the results.
local other = require("@lute/vm").create("./other")
time("call another VM 10,000 times", function() for i = 1, 10000 do assert(select(-1, other.add(i, 1)) == i + 1) end end)
