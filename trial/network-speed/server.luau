-- For the client of peer.c, which measures. Ends when it is stopped.
local server = require("@lute/net/server").serve({ port = tonumber(require("@lute/process").env.PORT), hostname = "127.0.0.1",
	handler = function(request, server) if server:upgrade(request) then return nil end return "pears" end,
	websocket = { message = function(socket, message) socket:send(message) end } })

while true do require("@lute/task").wait(1) end
