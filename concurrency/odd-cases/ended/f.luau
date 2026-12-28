local task=require("@lute/task")
local dead = task.spawn(function() end)
local waits = task.spawn(function() task.wait(0.01) end)
local function why(...) print(pcall(...)) end
why(task.delay, 0, waits)
why(task.spawn) why(task.delay,1) why(task.delay, 1, 'soon') why(task.resume, print) why(task.delay, 'soon', print) why(task.delay, {}, print) why(task.deferSelf, 1)
why(table.sort, { 2, 1 }, function() task.wait() end)
why(function() return setmetatable({}, { __index = task.wait }).x end)
