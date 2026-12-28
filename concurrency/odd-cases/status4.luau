local task=require("@lute/task")
task.spawn(function() task.wait(0.02) error("late") end) task.wait(0.01) error("main")
