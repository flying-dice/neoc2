--!strict
--!optimize 1
--[[
PostgreSQL for scripts, with the names of the Rust crate `sqlx`.

	local sqlx = require("@sqlx")
	local pool = sqlx.PgPool.connect("postgres://")
	local row = sqlx.query("SELECT name FROM users WHERE id = $1"):bind(7):fetch_one(pool)
	print(row:get("name"))

What is missing in an address comes from the variables `PGHOST`, `PGPORT`, `PGUSER`, `PGPASSWORD` and `PGDATABASE`, as in Rust.
]]
local native = require("@self/native")

-- Opaque to scripts, so that nobody makes one from a text.
export type PgPool = typeof(setmetatable({}, {} :: { __type: "PgPool" }))

export type PgRow = {
	-- A column by its name, or by its place from 0 on, as in Rust. `NULL` is `nil`.
	get: (self: PgRow, column: string | number) -> any,
	len: (self: PgRow) -> number,
}

export type PgQueryResult = { rows_affected: (self: PgQueryResult) -> number }

export type Query = {
	-- For `$1`, `$2` and so on, in this order.
	bind: (self: Query, value: (string | number | boolean | buffer)?) -> Query,
	execute: (self: Query, pool: PgPool) -> PgQueryResult,
	fetch_all: (self: Query, pool: PgPool) -> { PgRow },
	-- An error if there is no row.
	fetch_one: (self: Query, pool: PgPool) -> PgRow,
	-- `nil` if there is no row.
	fetch_optional: (self: Query, pool: PgPool) -> PgRow?,
}

export type RawSql = { execute: (self: RawSql, pool: PgPool) -> PgQueryResult }

local keys_of_pools: { [any]: string } = setmetatable({}, { __mode = "k" }) :: any

local function new_pool(key: string): PgPool
	local pool = table.freeze({}) :: any
	keys_of_pools[pool] = key
	return pool
end

-- For a function that a script calls: the error is at the line of the script. With more than `optimize 1`, Luau would make one function of both.
local function key_of(pool: any): string
	return keys_of_pools[pool] or error("PgPool expected", 3)
end

local PgPool = {}

-- Waits until there is a connection, and fails if there is none.
function PgPool.connect(url: string): PgPool
	return new_pool(native.connect(url))
end

-- Connects with the first query. A module can call this while it loads.
function PgPool.connect_lazy(url: string): PgPool
	return new_pool(native.connect_lazy(url))
end

local PgQueryResult = {}
PgQueryResult.__index = PgQueryResult

function PgQueryResult.rows_affected(self: any): number
	return self.changed
end

local function new_result(changed: number): PgQueryResult
	return table.freeze(setmetatable({ changed = changed }, PgQueryResult)) :: any
end

local PgRow = {}
PgRow.__index = PgRow

function PgRow.get(self: any, column: string | number): any
	local place = if type(column) == "number" then column + 1 else self.places[column]
	if place == nil then
		error(`no column found for name: {column}`, 2)
	elseif place % 1 ~= 0 or place < 1 or place > self.count then
		error(`column index out of bounds: the len is {self.count}, but the index is {column}`, 2)
	end
	return self.values[place]
end

function PgRow.len(self: any): number
	return self.count
end

local Query = {}
Query.__index = Query

function Query.bind(self: any, value: any): Query
	table.insert(self.parameters, { value = if type(value) == "buffer" then buffer.tostring(value) else value })
	return self
end

function Query.execute(self: any, pool: PgPool): PgQueryResult
	return new_result(native.execute(key_of(pool), self.sql, self.parameters))
end

local function fetch(query: any, key: string, only_first: boolean): { PgRow }
	local fetched = native.fetch(key, query.sql, query.parameters, only_first)
	local places = {}
	for place, name in fetched.columns do
		places[name] = place
	end
	local rows = {}
	for index, values in fetched.rows do
		rows[index] = setmetatable({ places = places, count = #fetched.columns, values = values }, PgRow) :: any
	end
	return rows
end

function Query.fetch_all(self: any, pool: PgPool): { PgRow }
	return fetch(self, key_of(pool), false)
end

function Query.fetch_optional(self: any, pool: PgPool): PgRow?
	return fetch(self, key_of(pool), true)[1]
end

function Query.fetch_one(self: any, pool: PgPool): PgRow
	local row = fetch(self, key_of(pool), true)[1]
	return row or error("no rows returned by a query that expected to return at least one row", 2)
end

local RawSql = {}
RawSql.__index = RawSql

function RawSql.execute(self: any, pool: PgPool): PgQueryResult
	return new_result(native.execute_raw(key_of(pool), self.sql))
end

return table.freeze({
	PgPool = table.freeze(PgPool),
	-- One statement, whose values are bound and never part of the text.
	query = function(sql: string): Query
		return setmetatable({ sql = sql, parameters = {} }, Query) :: any
	end,
	-- Any number of statements without parameters, in one transaction unless they say otherwise.
	raw_sql = function(sql: string): RawSql
		return setmetatable({ sql = sql }, RawSql) :: any
	end,
})
