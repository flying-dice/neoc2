--!strict
--!optimize 1
-- `@lute/fs`. As in Lute, a coroutine that calls one of these functions waits until the system has answered, and the others go on.
local fs = require("@rust/lute").fs
local open = require("@neoc/fs").open
local handles = require("@neoc/handles")
local native_time = require("@neoc/time")
local task = require("@lute/task")
local time = require("@lute/time")
local text_at = require("@internal/arguments").text_at

-- Lute has nothing in it that a script can read. The definitions of Lute say that these two are there.
export type FileHandle = { fd: number, err: number }
export type HandleMode = "r" | "w" | "x" | "a" | "r+" | "w+" | "x+" | "a+"
export type FileType = "file" | "dir" | "link" | "fifo" | "socket" | "char" | "block" | "unknown"
export type FileMetadata = {
	type: FileType,
	permissions: { readonly: boolean },
	size: number,
	created: time.Duration,
	accessed: time.Duration,
	modified: time.Duration,
}
export type WatchHandle = { close: (self: WatchHandle) -> () }
export type WatchEvent = { change: boolean, rename: boolean }
export type DirectoryEntry = { name: string, type: FileType }

-- For what `pcall` gives of a function of Rust that waits: such an error has no line of the script in front, as in Lute. `before` and `after` are what Lute has around
-- what the system says.
local function checked<R...>(before: string, after: string, ok: boolean, ...: R...): R...
	if ok then
		return ...
	end
	local problem: any = ...
	-- It is a text if there is no memory, or after a panic in the crate.
	error(if type(problem) == "table" then before .. problem.message .. after else problem, 0)
end

-- A path or mode as Lute reads it: a text ends at its first zero byte in C.
local function until_zero(text: string): string
	return string.match(text, "^%Z*") :: string
end

-- These are for a function that a script calls: an error is at the line of the script, and says what Lute says.

-- Lute's texts for this and for a wrong mode end with a line break.
local function check_count(is_right: boolean, problem: string)
	if not is_right then
		error(`{problem}\n`, 3)
	end
end

local function check_mode(mode: string)
	if string.find(mode, "[^rwxa+]") then
		error(`Error decoding mode: {mode}\n`, 3)
	end
end

-- The handles that `open` gave, with their numbers in Rust. Lute takes nothing else for a handle.
local numbers_of_handles: { [any]: number } = setmetatable({}, { __mode = "k" }) :: any

-- `close` says that a file is closed in other words.
local function check_handle(handle: any, if_closed: string): number
	local fd = numbers_of_handles[handle]
	if fd == nil then
		error("Error: expected file handle", 3)
	elseif not fs.is_open(fd) then
		error(if_closed, 3)
	end
	return fd
end

local function since_1970(seconds: string, nanoseconds: string): time.Duration
	return native_time.since_1970(tonumber(seconds), tonumber(nanoseconds))
end

-- Named as in Lute, which `debug.info` tells a script. A function takes `...` where Lute counts the arguments or has another error for a
-- missing one than for `nil`.
local library = {}

function library.open(...: any): FileHandle
	check_count(select("#", ...) >= 1, "Error: no file supplied")
	local path = until_zero(text_at(1, "open", ...))
	local mode = if select(2, ...) == nil then "r" else until_zero(text_at(2, "open", ...))
	check_mode(mode)
	local number = checked(`Error opening file {path}: `, "", pcall(open, path, mode))
	-- If this coroutine is closed before it gets here, the file is closed.
	fs.take(number)
	local handle = newproxy() :: any
	numbers_of_handles[handle] = number
	return handle
end

function library.read(handle: FileHandle): string
	return checked("", "", pcall(fs.read, check_handle(handle, "File handle is closed")))
end

function library.write(...: any)
	local fd = check_handle((...), "File handle is closed")
	checked("", "", pcall(fs.write, fd, text_at(2, "write", ...)))
end

function library.close(handle: FileHandle)
	checked("", "", pcall(fs.close, check_handle(handle, "File handle is already closed")))
end

function library.stat(...: any): FileMetadata
	local path = until_zero(text_at(1, "stat", ...))
	local kind, size, is_readonly, times =
		checked(`Error getting metadata of file {path}: `, "", pcall(fs.metadata, path))
	return {
		type = kind :: FileType,
		permissions = { readonly = is_readonly },
		size = size,
		created = since_1970(times[1], times[2]),
		accessed = since_1970(times[3], times[4]),
		modified = since_1970(times[5], times[6]),
	}
end

function library.remove(...: any)
	check_count(select("#", ...) >= 1, "Error: no file supplied")
	check_count(select("#", ...) == 1, "Error: too many arguments supplied")
	local path = until_zero(text_at(1, "remove", ...))
	checked(`Error removing file {path}: `, "", pcall(fs.remove, path))
end

function library.type(...: any): FileType
	local path = until_zero(text_at(1, "type", ...))
	return checked(`Error getting type of file {path}: `, "", pcall(fs.file_type, path)) :: FileType
end

function library.mkdir(...: any)
	check_count(select("#", ...) == 1, "Error: expected 1 argument")
	local path = until_zero(text_at(1, "mkdir", ...))
	checked(`Error creating directory {path}: `, "", pcall(fs.create_directory, path))
end

function library.link(...: any)
	check_count(select("#", ...) <= 2, "link: too many arguments supplied")
	local source, target = until_zero(text_at(1, "link", ...)), until_zero(text_at(2, "link", ...))
	checked(`link: Error creating link from {source} to {target}: `, "", pcall(fs.link, source, target))
end

function library.symlink(...: any)
	check_count(select("#", ...) <= 2, "symlink: too many arguments supplied")
	local source, target = until_zero(text_at(1, "symlink", ...)), until_zero(text_at(2, "symlink", ...))
	checked(`symlink: Error creating symlink from {source} to {target}: `, "", pcall(fs.symlink, source, target))
end

function library.exists(...: any): boolean
	check_count(select("#", ...) <= 1, "exists: too many arguments supplied")
	local path = until_zero(text_at(1, "exists", ...))
	return checked(`exists: Error checking existence of {path}: `, "", pcall(fs.exists, path))
end

function library.copy(...: any)
	check_count(select("#", ...) <= 2, "copy: too many arguments supplied")
	local source, target = until_zero(text_at(1, "copy", ...)), until_zero(text_at(2, "copy", ...))
	checked(`copy: Error copying file from {source} to {target}: `, "", pcall(fs.copy, source, target))
end

function library.listdir(...: any): { DirectoryEntry }
	check_count(select("#", ...) <= 1, "listdir: too many arguments supplied")
	local path = until_zero(text_at(1, "listdir", ...))
	local names_and_types =
		checked(`listdir: Error listing directory {path} (`, ")", pcall(fs.list_directory, path))
	local entries = table.create(#names_and_types // 2)
	for place = 1, #names_and_types, 2 do
		table.insert(entries, { name = names_and_types[place], type = names_and_types[place + 1] })
	end
	return entries
end

function library.rmdir(...: any)
	check_count(select("#", ...) >= 1, "rmdir: no path supplied")
	check_count(select("#", ...) == 1, "rmdir: too many arguments supplied")
	local path = until_zero(text_at(1, "rmdir", ...))
	checked(`Error removing directory {path}: `, "", pcall(fs.remove_directory, path))
end

-- All handles of `watch`. A handle is the object of Rust itself, which stops watching when it is collected.
local watch_handles: { [any]: true } = setmetatable({}, { __mode = "k" }) :: any
-- For each handle that is open. As in Lute, a callback goes with its handle, unless it has that handle itself: then both stay until it is closed.
local callbacks: { [any]: (string, WatchEvent) -> () } = setmetatable({}, { __mode = "k" }) :: any
-- For the number of each watcher, as a text, which Rust gives in a list.
local handles_by_number: { [string]: any } = setmetatable({}, { __mode = "v" }) :: any
-- From the first one, because the metatable of a handle does not have it.
local close_in_rust: ((any) -> ())?
-- All watchers here, and none of a script that uses the crate itself. From the first one.
local group: typeof(fs.new_watch_group())?

-- What `tell` has to call, in this order.
local changes_to_tell: { { listeners: { (string, WatchEvent) -> () }, name: string, kind: string } } = {}

-- As in Lute, who is open now hears of all of this, also if it is closed meanwhile.
local function take_changes(group_number: number)
	local lists, places, names, kinds = fs.take_changes(group_number)
	local listeners = {}
	for _, list in lists do
		local of_list = {}
		for _, watcher in string.split(list, " ") do
			local handle = handles_by_number[watcher]
			local callback = if handle then callbacks[handle] else nil
			if callback then
				table.insert(of_list, callback)
			end
		end
		table.insert(listeners, of_list)
	end
	for index, name in names do
		local change = { listeners = listeners[tonumber(places[index]) :: number], name = name, kind = kinds[index] }
		table.insert(changes_to_tell, change)
	end
end

local function close_watcher(name: string, ...: any)
	if select("#", ...) == 0 then
		error(`missing argument #1 to '{name}' (userdata expected)`, 3)
	end
	local handle = ...
	if type(handle) ~= "userdata" then
		error(`invalid argument #1 to '{name}' (userdata expected, got {typeof(handle)})`, 3)
	end
	if not watch_handles[handle] or not close_in_rust or not group then
		error("Invalid fs event handle", 3)
	end
	-- It still hears of a change whose turn has come before this, although `tell` has not run yet.
	take_changes(group:number())
	close_in_rust(handle)
	-- What only this one has can be collected at once, such as another handle.
	callbacks[handle] = nil
end

local watch_metatable = {
	__type = "WatchHandle",
	-- A script can get at it with `getmetatable`.
	__index = function(_, key: any)
		if type(key) ~= "string" and type(key) ~= "number" then
			error(`invalid argument #-1 to 'WatchHandle.__index' (string expected, got {typeof(key)})`, 2)
		end
		if key ~= "close" then
			return nil
		end
		-- As in Lute, this is another function each time.
		local function close(...: any)
			close_watcher(`WatchHandle.{key}`, ...)
		end
		return close
	end,
}

local is_telling = false
-- There is a watcher that `tell` may not have waited for.
local has_new = false

-- Until so many calls have run, there are no more. Many changes for many watchers would take much memory otherwise. One watcher never has more of them,
-- so there Lute's order is kept: what a call defers runs after all of them.
local MOST_AT_ONCE = 16384

local function tell_changes(group_number: number)
	take_changes(group_number)
	local changes = changes_to_tell
	changes_to_tell = {}
	local count = 0
	for _, change in changes do
		for _, callback in change.listeners do
			local event = {
				change = string.find(change.kind, "change") ~= nil,
				rename = string.find(change.kind, "rename") ~= nil,
			}
			-- Not `defer`: that would be another turn, and what else has finished would come before it.
			task.spawn(callback, change.name, event)
			count += 1
			if count % MOST_AT_ONCE == 0 then
				task.deferSelf()
			end
		end
	end
end

-- Until all watchers are closed, this keeps the program running. It is one for all of them, so that they hear of each change in the order of the system.
local function tell(group_number: number)
	while true do
		if fs.has_changes(group_number) then
			tell_changes(group_number)
		elseif has_new then
			has_new = false
		else
			is_telling = false
			return
		end
	end
end

function library.watch(...: any): WatchHandle
	local path = until_zero(text_at(1, "watch", ...))
	local callback = select(2, ...)
	if type(callback) ~= "function" then
		local problem = if select("#", ...) < 2
			then "missing argument #2 to 'watch' (function expected)"
			else `invalid argument #2 to 'watch' (function expected, got {typeof(callback)})`
		error(problem, 2)
	end
	local own_group = group or fs.new_watch_group()
	group = own_group
	local is_right, watcher = pcall(own_group.watch, own_group, path)
	if not is_right then
		error(if type(watcher) == "table" then watcher.message else watcher, 2)
	end
	local number = tostring(watcher:number())
	close_in_rust = close_in_rust or watcher.close
	local handle = handles.with_metatable(watcher, watch_metatable) :: any
	watch_handles[handle] = true
	callbacks[handle] = callback
	handles_by_number[number] = handle
	has_new = true
	if not is_telling then
		is_telling = true
		task.spawn(tell, own_group:number())
	end
	return handle
end

-- The types are those of Lute's `definitions/fs.luau`.
return table.freeze({
	open = library.open :: (path: string, mode: HandleMode?) -> FileHandle,
	read = library.read,
	write = library.write :: (handle: FileHandle, contents: string) -> (),
	close = library.close,
	stat = library.stat :: (path: string) -> FileMetadata,
	remove = library.remove :: (path: string) -> (),
	type = library.type :: (path: string) -> FileType,
	mkdir = library.mkdir :: (path: string) -> (),
	link = library.link :: (src: string, dest: string) -> (),
	symlink = library.symlink :: (src: string, dest: string) -> (),
	exists = library.exists :: (path: string) -> boolean,
	copy = library.copy :: (src: string, dest: string) -> (),
	listdir = library.listdir :: (path: string) -> { DirectoryEntry },
	rmdir = library.rmdir :: (path: string) -> (),
	watch = library.watch :: (path: string, callback: (filename: string, event: WatchEvent) -> ()) -> WatchHandle,
})
