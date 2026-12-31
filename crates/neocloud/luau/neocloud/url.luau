--!strict
--!optimize 1
local native = require("@neocloud-host/url")

-- `href` is the whole URL, normalized. What is not there is `nil`, except that `username` is then empty.
export type Url = {
	href: string,
	username: string,
	host: string?,
	password: string?,
	query: string?,
	fragment: string?,
}

return table.freeze({
	-- `nil` for a text that is no absolute URL.
	parse = native.parse :: (text: string) -> Url?,
})
