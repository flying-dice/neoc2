local fs, task, process = require("@lute/fs"), require("@lute/task"), require("@lute/process")
local function busy(s) local t = os.clock() while os.clock() - t < s do end end
for i = 1, 5 do task.spawn(function() process.run({"sh", "-c", "sleep 0." .. (6 - i) .. "6"}) print("p", i) end) end
for i = 1, 3 do task.delay(0.1 * i, function() print("d", i) busy(0.15) fs.stat("g") print("s", i) end) end
