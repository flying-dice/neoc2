--!strict
-- `@lute/task`. Lute's `wait` and `delay` also take a duration of `@lute/time`, which is not built yet:
-- here, `wait` waits 0 seconds for one, which still lets others run, as it does for anything that is not a number. `delay` refuses it.
return require("@neoc/task")
