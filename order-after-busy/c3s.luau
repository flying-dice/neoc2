local fs, task, process = require("@lute/fs"), require("@lute/task"), require("@lute/process")
local function busy(s) local t = os.clock() while os.clock() - t < s do end end
for _, x in {"a","b","c"} do pcall(fs.rmdir, "g3/"..x) end
pcall(fs.rmdir, "g3") fs.mkdir("g3") task.wait(0.05)
local h
h = fs.watch("g3", function(name) print("change", name)
 if name == "a" then task.spawn(process.run, {"mkdir", "g3/c"}) busy(0.3) h:close() end end)
task.wait(0.05)
task.spawn(process.run, {"mkdir", "g3/a"}) busy(0.3)
task.defer(function() task.spawn(process.run, {"mkdir", "g3/b"}) busy(0.3) print("one") end)
task.wait(0.05) task.wait(0.1)
h = fs.watch("g3", function(name) print("again", name) end)
process.run({"rmdir", "g3/a"}) task.wait(0.1) h:close() print("end")
