local fs, task, process = require("@lute/fs"), require("@lute/task"), require("@lute/process")
local function busy(s) local t = os.clock() while os.clock() - t < s do end end
for _, x in {"a","b","c"} do pcall(fs.rmdir, "g4/"..x) end
pcall(fs.rmdir, "g4") fs.mkdir("g4") task.wait(0.05)
local h = fs.watch("g4", print) task.wait(0.05)
h:close()
task.defer(function() h = fs.watch("g4", function(name) print("change", name) end)
 task.spawn(process.run, {"mkdir", "g4/a"}) busy(0.3) print("one") end)
task.defer(function() h:close() print("two") end)
task.wait(0.05) task.wait(0.1) print("end")
