local task=require("@lute/task")
local function many() return table.unpack(table.create(7999, 1)) end
local ends=task.delay(0.05, many)
print(pcall(coroutine.resume, ends)) print(coroutine.status(ends))
