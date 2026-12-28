-- Prints the milliseconds of each kind of work with files, in the current folder.
local fs = require("@lute/fs")
local function time(name, work) local start = os.clock() work() print(name, (os.clock() - start) * 1000) end
local N, small, big = 2000, string.rep("a", 1000), string.rep("a", 64 * 2^20)
fs.mkdir("d")
time("write 2,000 files of 1 KB", function() for i = 1, N do local f = fs.open("d/" .. i, "w") fs.write(f, small) fs.close(f) end end)
time("read 2,000 files of 1 KB", function() for i = 1, N do local f = fs.open("d/" .. i, "r") assert(#fs.read(f) == 1000) fs.close(f) end end)
time("stat 2,000 files", function() for i = 1, N do assert(fs.stat("d/" .. i)) end end)
time("list a folder of 2,000 files, 20 times", function() for _ = 1, 20 do assert(#fs.listdir("d") == N) end end)
time("write 64 MB", function() local f = fs.open("big", "w") fs.write(f, big) fs.close(f) end)
time("read 64 MB", function() local f = fs.open("big", "r") assert(#fs.read(f) == #big) fs.close(f) end)
time("copy 64 MB", function() fs.copy("big", "big2") end)
time("remove 2,000 files", function() for i = 1, N do fs.remove("d/" .. i) end end)
