--!strict
-- `@lute/task`. Lute's `wait` and `delay` also take a duration of `@lute/time`, which is not built yet:
-- here, `wait` takes one for no time, as it does anything that is not a number, and `delay` refuses it.
return require("@neoc/task")
