local task = require("@lute/task")
local md5 = require("@lute/crypto").hash.md5
print(task.wait(md5) < 10)
print(pcall(task.delay, md5, print))
