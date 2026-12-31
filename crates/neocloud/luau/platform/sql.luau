--!strict
--!optimize 1
--[[
`@neocloud/sql`: the app's own PostgreSQL database, through `src/sql.rs`.

	local rows = sql.query("SELECT id, doc FROM notes WHERE id = $1", { 7 })
	print(rows:get(1):get("doc"):get("title"))

A row is a JSON object with the columns by their names, and `json` or `jsonb` in it is a handle too. The type that a parameter has in the SQL decides how its
value goes there: a table or a handle becomes JSON, and a text for `jsonb` is JSON already. Other requests go on while one waits here.
]]
local native = require("@neocloud-host/sql")
local native_json = require("@neocloud-host/json")
local garbage = require("@neocloud-host/garbage")
local json = require("@neocloud-platform/json")

export type Statement = {
	-- Without `params` and `rows`, this can be several statements with `;` between them.
	sql: string,
	params: { any }?,
	-- Whether the result has `rows`, and not `rows_affected`.
	rows: boolean?,
}

type Add = (tokens: { string }, value: any) -> ()

-- As `json.flatten`, but a handle can be there too.
local function add_value(tokens: { string }, value: any)
	if type(value) == "userdata" and value ~= json.api.null then
		for _, token in native_json.flatten(value) do
			table.insert(tokens, token)
		end
	elseif type(value) == "number" and math.abs(value) >= 2 ^ 53 and math.abs(value) < 2 ^ 64 then
		-- It may have been rounded already. As a float, a `bigint` does not take it, unlike an integer of a handle. The exponent changes no digit.
		table.insert(tokens, "n" .. string.format("%.0fe0", value))
	else
		json.flatten(value, tokens, 1)
	end
end

local function add_list(tokens: { string }, list: any, what: string, add_item: Add)
	if type(list) == "userdata" then
		add_value(tokens, list)
		return
	elseif type(list) ~= "table" then
		error(`{what} are a list, not a value of the type {typeof(list)}`, 0)
	end
	local count = 0
	for _ in next, list do
		count += 1
	end
	table.insert(tokens, "[")
	for place = 1, count do
		local item = rawget(list, place)
		if item == nil then
			error(`{what} are a list without names and without a nil`, 0)
		end
		add_item(tokens, item)
	end
	table.insert(tokens, "]")
end

local function add_params(tokens: { string }, params: any)
	add_list(tokens, if params == nil then {} else params, "the parameters", add_value)
end

-- `src/sql.rs` checks the names and the types.
local function add_statement(tokens: { string }, statement: any)
	if type(statement) ~= "table" then
		add_value(tokens, statement)
		return
	end
	table.insert(tokens, "{")
	for name, field in next, statement do
		if type(name) ~= "string" then
			error("a statement is a table with `sql`, `params` and `rows`", 0)
		end
		table.insert(tokens, "k" .. name)
		local add: Add = if name == "params" then add_params else add_value
		add(tokens, field)
	end
	table.insert(tokens, "}")
end

local function add_statements(tokens: { string }, statements: any)
	add_list(tokens, statements, "the statements", add_statement)
end

-- The functions below are for one that a script calls: an error is at the line of the script.

local function check_sql(sql: unknown)
	if type(sql) ~= "string" then
		error(`the SQL is a text, not a value of the type {typeof(sql)}`, 3)
	end
end

local function tokens_of(add: Add, value: any): { string }
	local tokens = {}
	local ok, problem = pcall(add, tokens, value)
	if not ok then
		error(problem, 3)
	end
	return tokens
end

local function run(action: any, ...: any): any
	-- A statement cannot be repeated if there is no room for its rows.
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

return table.freeze({
	api = table.freeze({
		-- The rows of one statement. If this fails, it has written nothing, unless the error says so.
		query = function(sql: string, params: { any }?): json.Array
			check_sql(sql)
			return json.found(run(native.query, sql, tokens_of(add_params, params)))
		end,
		-- How many rows it changed.
		exec = function(sql: string, params: { any }?): number
			check_sql(sql)
			return run(native.exec, sql, tokens_of(add_params, params))
		end,
		-- All in one transaction, or none. There is an object for each, with `rows` or `rows_affected`.
		batch = function(statements: { Statement }): json.Array
			return json.found(run(native.batch, tokens_of(add_statements, statements)))
		end,
	}),
})
