local fs, task, process = require("@lute/fs"), require("@lute/task"), require("@lute/process")
local function busy(s) local t = os.clock() while os.clock() - t < s do end end
for _, x in {"a","b","c"} do pcall(fs.rmdir, "g2/"..x) end
pcall(fs.rmdir, "g2") fs.mkdir("g2") task.wait(0.05)
local h
h = fs.watch("g2", function(name) print("change", name) if name == "a" then h:close() end end)
task.wait(0.05)
task.spawn(process.run, {"mkdir", "g2/a"})
busy(0.4)
task.defer(function() print("one") task.spawn(process.run, {"mkdir", "g2/b"}) busy(0.4) print("one end") end)
task.defer(function() print("two") task.spawn(process.run, {"mkdir", "g2/c"}) busy(0.4) print("two end") end)
task.wait(0.05) task.wait(0.1) print("end")
