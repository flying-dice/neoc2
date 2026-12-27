--!strict
--!optimize 1
-- `@lute/fs`. Lute's `copy`, `stat` and `watch` are not built yet.
local fs = require("@rust/lute").fs
local errors = require("@internal/errors")
local text_at = require("@internal/arguments").text_at

export type FileHandle = { fd: number, err: number }
export type HandleMode = "r" | "w" | "x" | "a" | "r+" | "w+" | "x+" | "a+"
export type FileType = "file" | "dir" | "link" | "fifo" | "socket" | "char" | "block" | "unknown"
export type DirectoryEntry = { name: string, type: FileType }

local function waiting<A..., R...>(action: (A...) -> R...): (A...) -> R...
	return errors.with_text_errors(action, errors.NO_LINE)
end

local close = waiting(fs.close)
local create_directory = waiting(fs.create_directory)
local exists = waiting(fs.exists)
local file_type = waiting(fs.file_type)
local link = waiting(fs.link)
local list_directory = waiting(fs.list_directory)
local open_to_read = waiting(fs.open_to_read)
local open_to_read_and_write = waiting(fs.open_to_read_and_write)
local open_to_write = waiting(fs.open_to_write)
local read = waiting(fs.read)
local remove = waiting(fs.remove)
local remove_directory = waiting(fs.remove_directory)
local symlink = waiting(fs.symlink)
local write = waiting(fs.write)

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

-- The handles that `open` gave, with their numbers in Rust. Lute takes nothing else for a handle, not even a table with the same fields.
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

-- Rust has one function for each kind of access: `r` or no mode only reads, a mode that ends in `+` reads and writes, and any other only writes.
local function open(path: string, mode: string): number
	if mode == "r" or mode == "" then
		return open_to_read(path)
	elseif string.sub(mode, -1) == "+" then
		return open_to_read_and_write(path, mode)
	end
	return open_to_write(path, mode)
end

-- The types are those of Lute's `definitions/fs.luau`. A function takes `...` where Lute counts the arguments or has
-- another error for a missing one than for `nil`.
return table.freeze({
	open = function(...: any): FileHandle
		check_count(select("#", ...) >= 1, "Error: no file supplied")
		local path = until_zero(text_at(1, "open", ...))
		local mode = if select(2, ...) == nil then "r" else until_zero(text_at(2, "open", ...))
		check_mode(mode)
		local handle = table.freeze({ fd = open(path, mode), err = 0 })
		numbers_of_handles[handle] = handle.fd
		return handle
	end :: (path: string, mode: HandleMode?) -> FileHandle,
	read = function(handle: FileHandle): string
		return read(check_handle(handle, "File handle is closed"))
	end,
	write = function(...: any)
		local fd = check_handle((...), "File handle is closed")
		write(fd, text_at(2, "write", ...))
	end :: (handle: FileHandle, contents: string) -> (),
	close = function(handle: FileHandle)
		close(check_handle(handle, "File handle is already closed"))
	end,
	remove = function(...: any)
		check_count(select("#", ...) >= 1, "Error: no file supplied")
		check_count(select("#", ...) == 1, "Error: too many arguments supplied")
		remove(until_zero(text_at(1, "remove", ...)))
	end :: (path: string) -> (),
	type = function(...: any): FileType
		return file_type(until_zero(text_at(1, "type", ...))) :: FileType
	end :: (path: string) -> FileType,
	mkdir = function(...: any)
		check_count(select("#", ...) == 1, "Error: expected 1 argument")
		create_directory(until_zero(text_at(1, "mkdir", ...)))
	end :: (path: string) -> (),
	link = function(...: any)
		check_count(select("#", ...) <= 2, "link: too many arguments supplied")
		link(until_zero(text_at(1, "link", ...)), until_zero(text_at(2, "link", ...)))
	end :: (src: string, dest: string) -> (),
	symlink = function(...: any)
		check_count(select("#", ...) <= 2, "symlink: too many arguments supplied")
		symlink(until_zero(text_at(1, "symlink", ...)), until_zero(text_at(2, "symlink", ...)))
	end :: (src: string, dest: string) -> (),
	exists = function(...: any): boolean
		check_count(select("#", ...) <= 1, "exists: too many arguments supplied")
		return exists(until_zero(text_at(1, "exists", ...)))
	end :: (path: string) -> boolean,
	listdir = function(...: any): { DirectoryEntry }
		check_count(select("#", ...) <= 1, "listdir: too many arguments supplied")
		local names_and_types = list_directory(until_zero(text_at(1, "listdir", ...)))
		local entries = table.create(#names_and_types // 2)
		for place = 1, #names_and_types, 2 do
			table.insert(entries, { name = names_and_types[place], type = names_and_types[place + 1] })
		end
		return entries
	end :: (path: string) -> { DirectoryEntry },
	rmdir = function(...: any)
		check_count(select("#", ...) >= 1, "rmdir: no path supplied")
		check_count(select("#", ...) == 1, "rmdir: too many arguments supplied")
		remove_directory(until_zero(text_at(1, "rmdir", ...)))
	end :: (path: string) -> (),
})
