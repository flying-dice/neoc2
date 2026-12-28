-- A client and a server of WebSockets in the same script.
local net = require("@lute/net")
local server = net.server.serve({ port = 0, hostname = "127.0.0.1",
	handler = function(request, server) server:upgrade(request) end,
	websocket = { message = function(socket, message) socket:send(message) end } })
local start, count, socket = 0, 0, nil
socket = net.client.websocket("ws://127.0.0.1:" .. server.port, {
	onmessage = function(message) count += 1 if count == 5000 then print("send 5,000 WebSocket messages there and back", (os.clock() - start) * 1000) socket:close() server.close() else socket:send(message) end end })
start = os.clock()
socket:send(string.rep("a", 100))
