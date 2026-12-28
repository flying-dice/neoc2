local task=require("@lute/task")
local ended = task.spawn(function() end)
task.defer(ended, table.unpack(table.create(7998, 1)))
print(coroutine.status(ended)) print(coroutine.close(ended))
