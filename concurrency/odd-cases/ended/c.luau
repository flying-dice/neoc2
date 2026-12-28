local task=require("@lute/task")
local many = table.create(3900, 1)
local asks = task.spawn(function() print(select('#', coroutine.yield(table.unpack(many)))) end)
task.defer(asks, table.unpack(many))
