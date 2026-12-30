--!strict
--!optimize 1
-- `@lute/net/client`. Apps reach no other servers, so each call is an error that says so. It is there because `@lute/net` has it next to the server.
local client = require("@rust/lute").net_client
local text_at = require("@internal/arguments").text_at

export type Metadata = {
	method: string?,
	body: string?,
	headers: { [string]: string }?,
}

export type Response = {
	body: string,
	headers: { [string]: string },
	status: number,
	ok: boolean,
}

return table.freeze({
	request = function(...: any): Response
		return client.request(text_at(1, "request", ...))
	end,
	websocket = function(...: any): never
		return client.connect(text_at(1, "websocket", ...))
	end,
})
