-- Lute puts a function without `...` where it is called, and does not show it.
local function sell(...)
	error("sold out")
end
sell()
return 1
