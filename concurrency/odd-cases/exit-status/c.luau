local task=require("@lute/task")
task.wait(0.01) task.deferSelf() error("x")
