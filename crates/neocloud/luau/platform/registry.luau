--!strict
--!optimize 1
--[[
`kv://apps/registry`: what apps show on the desktop, through `src/kv.rs`.

	local registry = require("kv://apps/registry")
	registry:put("notes", { title = "Notes", url = "/apps/notes/" })
	print(registry:list({ limit = 1000 }):get(1):get("value"):get("title"))

An app only publishes under its own name. `@neocloud/kv` uses the functions beside `api` too. Other requests go on while one waits here.
]]
local native = require("@neocloud-host/kv")
local native_json = require("@neocloud-host/json")
local garbage = require("@neocloud-host/garbage")
local json = require("@neocloud-platform/json")

export type ListOptions = {
	-- From 1 to 1000, and otherwise the nearest of these.
	limit: number?,
}

local MOST_LISTED = 1000
local LISTED = 100

-- The functions below are for one that a script calls: an error is at the line of the script.

local function check_key(key: unknown)
	if type(key) ~= "string" then
		error(`a key is a text, not a value of the type {typeof(key)}`, 3)
	end
end

-- An entry that stays although it should not is worse than an error.
local function check_no_options(options: unknown)
	if options ~= nil then
		error("`put` takes a key and a value, and no options such as `ttl`", 3)
	end
end

-- What the native functions take for a value: they wait, and so cannot take a handle.
local function tokens_of(value: any): { string }
	local tokens = {}
	local ok, result
	if type(value) == "userdata" and value ~= json.api.null then
		ok, result = pcall(native_json.flatten, value)
		tokens = result
	else
		ok, result = pcall(json.flatten, value, tokens, 0)
	end
	if not ok then
		error(result, 3)
	end
	return tokens
end

local function run(action: any, ...: any): any
	if native.is_nearly_full() then
		garbage.collect()
	end
	local ok, result = pcall(action, ...)
	if ok then
		return result
	elseif type(result) == "table" then
		error(result.message, 3)
	end
	-- Such as that the request was stopped.
	error(result, 0)
end

local function limit_of(options: any): number
	if options == nil then
		return LISTED
	elseif type(options) ~= "table" then
		error(`the options of \`list\` are a table, not a value of the type {typeof(options)}`, 3)
	end
	for name in next, options do
		if name ~= "limit" then
			error(`\`list\` has only the option \`limit\`, and not \`{tostring(name)}\``, 3)
		end
	end
	local limit = rawget(options, "limit")
	if limit == nil then
		return LISTED
	elseif type(limit) ~= "number" or limit % 1 ~= 0 then
		error("the `limit` of `list` is a whole number", 3)
	end
	return math.clamp(limit, 1, MOST_LISTED)
end

local registry: any

local function check_self(self: unknown, name: string)
	if self ~= registry then
		error(`call this with a colon, as registry:{name}(...)`, 3)
	end
end

registry = table.freeze({
	-- In place of what the app has published before. `value` is plain data or a JSON handle.
	put = function(self: any, key: string, value: any, options: nil)
		check_self(self, "put")
		check_key(key)
		check_no_options(options)
		run(native.registry_put, key, tokens_of(value))
	end,
	-- Objects with `key` and `value`, in the order of the keys.
	list = function(self: any, options: ListOptions?): json.Array
		check_self(self, "list")
		return json.found(run(native.registry_list, limit_of(options)))
	end,
})

return table.freeze({
	api = registry,
	check_key = check_key,
	check_no_options = check_no_options,
	tokens_of = tokens_of,
	run = run,
})
