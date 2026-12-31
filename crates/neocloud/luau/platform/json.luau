--!strict
--!optimize 1
--[[
JSON values as handles, for `@neocloud/json` and `@neocloud/http`. The document stays in `src/json.rs`, and a handle leads to one object or array in it:

	local note = json.object()
	note:set("title", "Pears")
	note:set("tags", { "fruit" })
	print(note:get("tags"):get(1), note:get("tags"):len())

`get` gives a text, number or boolean as it is, `nil` for `null` and for what is not there, and a handle for an object or array. That is the one in the document,
so a change is seen there. `set` and `push` make a copy of what they get.

`to_table` gives plain tables, with `json.null` for each `null`, because a table keeps no `nil`. That is one value, always the same, so compare it with `==`. It is
no `nil`, and so counts as true in a condition. Whatever takes a value takes it as `null`, as it does `nil`.

An integer that no Luau number has exactly, such as 2^53 + 1, stays as it is in the document. `get` and `to_table` refuse it.

`level` is whose line is in front of an error, as for Luau's `error`, from the function that has this parameter. With 0, there is none.
]]
local native = require("@neocloud-host/json")
local handles = require("@neocloud-host/handles")
local garbage = require("@neocloud-host/garbage")

export type Array = {
	get: (self: Array, place: number) -> any,
	set: (self: Array, place: number, value: any) -> (),
	push: (self: Array, value: any) -> (),
	len: (self: Array) -> number,
	to_table: (self: Array) -> { any },
}

export type Object = {
	get: (self: Object, name: string) -> any,
	set: (self: Object, name: string, value: any) -> (),
	len: (self: Object) -> number,
	to_table: (self: Object) -> { [string]: any },
}

local NO_ROOM = native.no_room()
-- As in `src/json.rs`, which would find more too. This keeps a table that is in itself from filling the VM.
local DEEPEST = 127

-- What `to_table` gives an array, so that an empty one does not become an object when it comes back.
local LIST = table.freeze({})

-- `null` in plain tables. A userdata without anything in it, so no script can change it. It is no handle: check for it before a userdata is taken for one.
local NULL: any = handles.new(table.freeze({
	__metatable = "the JSON null",
	__tostring = function(): string
		return "null"
	end,
	__type = "null",
}))

local function further(level: number): number
	return if level == 0 then 0 else level + 1
end

-- Handles that no script has any more take up room until Luau collects them. So this does that once, if there is none left.
local function try(level: number, action: any, ...: any): any
	local ok, result = pcall(action, ...)
	if not ok and result == NO_ROOM then
		garbage.collect()
		ok, result = pcall(action, ...)
	end
	if not ok then
		error(result, further(level))
	end
	return result
end

local flatten: (value: any, tokens: { string }, depth: number) -> ()

local function flatten_table(value: { [any]: any }, tokens: { string }, depth: number)
	if depth == DEEPEST then
		error(`more than {DEEPEST} tables in each other are no JSON`, 0)
	end
	local count = 0
	for _ in next, value do
		count += 1
	end
	if getmetatable(value :: any) == LIST or (count > 0 and rawlen(value) == count) then
		table.insert(tokens, "[")
		for place = 1, count do
			local item = rawget(value, place)
			if item == nil then
				error("a table with gaps, or with both items and names, is no JSON", 0)
			end
			flatten(item, tokens, depth + 1)
		end
		table.insert(tokens, "]")
	else
		table.insert(tokens, "{")
		for name, field in next, value do
			if type(name) ~= "string" then
				error("a table with gaps, or with both items and names, is no JSON", 0)
			end
			table.insert(tokens, "k" .. name)
			flatten(field, tokens, depth + 1)
		end
		table.insert(tokens, "}")
	end
end

-- Adds the tokens that `native.build` takes.
function flatten(value: any, tokens: { string }, depth: number)
	local kind = type(value)
	if value == nil or value == NULL then
		table.insert(tokens, "z")
	elseif kind == "boolean" then
		table.insert(tokens, if value then "t" else "f")
	elseif kind == "number" then
		if value ~= value or math.abs(value) == math.huge then
			error(`the number {value} is no JSON`, 0)
		end
		-- So that a whole number does not get an exponent, and with it a point. From 2^53 on, `tostring` ends in zeros that make another integer of it.
		local size = if value % 1 == 0 then math.abs(value) else math.huge
		local text = if size < 2 ^ 53
			then string.format("%d", value)
			elseif size < 2 ^ 64 then string.format("%.0f", value)
			else tostring(value)
		table.insert(tokens, "n" .. text)
	elseif kind == "string" then
		table.insert(tokens, "s" .. value)
	elseif kind == "table" then
		flatten_table(value, tokens, depth)
	elseif kind == "userdata" then
		error("a plain table cannot hold a JSON handle: put it into a json.object() or json.array()", 0)
	else
		error(`a value of the type {typeof(value)} is no JSON`, 0)
	end
end

-- What the native functions take for a value: a handle is that already.
local function build(level: number, value: any): any
	if type(value) == "userdata" and value ~= NULL then
		return value
	end
	local tokens = {}
	local ok, problem = pcall(flatten, value, tokens, 0)
	if not ok then
		error(problem, further(level))
	end
	return try(further(level), native.build, tokens)
end

local function to_table(value: any): any
	local tokens = try(2, native.flatten_for_table, value)
	local place = 0
	local function read(): any
		place += 1
		local token = tokens[place]
		local kind, content = string.sub(token, 1, 1), string.sub(token, 2)
		if kind == "[" then
			local list, count = {}, 0
			while tokens[place + 1] ~= "]" do
				count += 1
				list[count] = read()
			end
			place += 1
			return setmetatable(list, LIST)
		elseif kind == "{" then
			local map = {}
			while tokens[place + 1] ~= "}" do
				place += 1
				local name = string.sub(tokens[place], 2)
				map[name] = read()
			end
			place += 1
			return map
		elseif kind == "s" then
			return content
		elseif kind == "n" then
			return tonumber(content)
		elseif kind == "z" then
			return NULL
		end
		return kind == "t"
	end
	return read()
end

local found: (value: any) -> any

local function check_name(name: unknown)
	if type(name) ~= "string" then
		error(`a JSON object has texts as names, not a value of the type {typeof(name)}`, 3)
	end
end

local function check_place(place: any)
	if type(place) ~= "number" or place % 1 ~= 0 then
		error("a JSON array has whole numbers as places", 3)
	end
end

local ObjectMethods = {}

function ObjectMethods.get(self: any, name: string): any
	check_name(name)
	return found(try(2, native.get, self, name))
end

function ObjectMethods.set(self: any, name: string, value: any)
	check_name(name)
	try(2, native.set, self, name, build(2, value))
end

function ObjectMethods.len(self: any): number
	return try(2, native.len, self)
end

ObjectMethods.to_table = to_table

local ArrayMethods = {}

function ArrayMethods.get(self: any, place: number): any
	check_place(place)
	if place < 1 or place > try(2, native.len, self) then
		return nil
	end
	return found(try(2, native.at, self, place))
end

function ArrayMethods.set(self: any, place: number, value: any)
	check_place(place)
	local count = try(2, native.len, self)
	if place < 1 or place > count + 1 then
		error(`the JSON array has {count} items, and so no place {place}`, 2)
	end
	try(2, native.put, self, place, build(2, value))
end

function ArrayMethods.push(self: any, value: any)
	try(2, native.put, self, try(2, native.len, self) + 1, build(2, value))
end

function ArrayMethods.len(self: any): number
	return try(2, native.len, self)
end

ArrayMethods.to_table = to_table

local ObjectType = table.freeze({
	__index = table.freeze(ObjectMethods),
	__metatable = "a JSON object",
	__type = "Object",
})
local ArrayType = table.freeze({
	__index = table.freeze(ArrayMethods),
	__metatable = "a JSON array",
	__type = "Array",
})

-- What a script gets for what a native function has found.
function found(value: any): any
	if type(value) ~= "userdata" then
		return value
	end
	return handles.with_metatable(value, if native.is_list(value) then ArrayType else ObjectType)
end

local function new(level: number, name: string, value: any, count: number): any
	if count > 0 then
		error(`json.{name} takes nothing`, further(level))
	end
	return found(build(further(level), value))
end

local function parse(level: number, text: string, what: string): any
	local ok, value = pcall(try, 0, native.parse, text)
	if not ok then
		error(`{what}: {value}`, further(level))
	end
	return found(try(further(level), native.value, value))
end

local function encode(level: number, value: any): string
	return try(further(level), native.text, build(further(level), value))
end

return table.freeze({
	api = table.freeze({
		-- For a `null` in a plain table. `to_table` gives it too, but `get` and `decode` give `nil`.
		null = NULL,
		-- The text of a handle or of plain data. A table without anything in it is an object, unless it is from `to_table` of an array.
		encode = function(value: any): string
			return encode(2, value)
		end,
		-- As `get` gives a value, so an object or array is a handle, which keeps each `null` and each empty array in it.
		decode = function(text: string): any
			if type(text) ~= "string" then
				error(`json.decode takes a text, not a value of the type {typeof(text)}`, 2)
			end
			return parse(2, text, "the text is not JSON")
		end,
		-- Both are empty at first.
		object = function(...: any): Object
			return new(2, "object", {}, select("#", ...))
		end,
		array = function(...: any): Array
			return new(2, "array", setmetatable({}, LIST), select("#", ...))
		end,
	}),
	parse = parse,
	encode = encode,
	-- For other files of the platform, whose native functions take tokens and give what `found` takes.
	flatten = flatten,
	found = found,
})
