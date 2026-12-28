local task=require("@lute/task")
local many = table.create(7900, 1)
local asks = task.spawn(function() print(select('#', coroutine.yield(table.unpack(many)))) end)
print(pcall(task.defer, asks, table.unpack(many)))
