--!strict
--!optimize 1
-- `@lute/net`.
local client = require("@self/client")
local server = require("@self/server")

export type Metadata = client.Metadata
export type Response = client.Response
export type ReceivedRequest = server.ReceivedRequest
export type ServerResponse = server.ServerResponse
export type Handler = server.Handler
export type Configuration = server.Configuration
export type Server = server.Server

return table.freeze({
	client = client,
	server = server,
})
