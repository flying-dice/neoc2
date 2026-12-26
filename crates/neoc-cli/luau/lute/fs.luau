--!strict
-- `@lute/fs`. Lute's `copy` and `watch` are not built yet.
local fs = require("@rust/lute").fs
local time = require("@lute/time")

local NANOSECONDS_PER_SECOND = 1_000_000_000

export type FileHandle = { read fd: number, read err: number }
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
export type DirectoryEntry = { name: string, type: FileType }

-- Rust has one function for each kind of access: `r` only reads, a mode that ends in `+` reads and writes, and any other only writes.
local function open(path: string, mode: string): number
	if mode == "r" then
		return fs.open_to_read(path)
	elseif string.sub(mode, -1) == "+" then
		return fs.open_to_read_and_write(path, mode)
	end
	return fs.open_to_write(path, mode)
end

-- An `i64` counts exactly, and becomes a number where that is exact too.
local function duration_since_1970(nanoseconds: any): time.Duration
	local seconds, rest = nanoseconds // NANOSECONDS_PER_SECOND, nanoseconds % NANOSECONDS_PER_SECOND
	-- Not `create`, which has no room for the seconds of a time after 2038.
	return time.duration.seconds(seconds:tonumber()) + time.duration.nanoseconds(rest:tonumber())
end

return table.freeze({
	open = function(path: string, mode: HandleMode?): FileHandle
		return table.freeze({ fd = open(path, mode or "r"), err = 0 })
	end,
	read = function(handle: FileHandle): string
		return fs.read(handle.fd)
	end,
	write = function(handle: FileHandle, contents: string)
		fs.write(handle.fd, contents)
	end,
	close = function(handle: FileHandle)
		fs.close(handle.fd)
	end,
	stat = function(path: string): FileMetadata
		local kind, size, is_readonly, created, accessed, modified = fs.metadata(path)
		return {
			type = kind :: FileType,
			permissions = { readonly = is_readonly },
			size = size,
			-- As in Lute, 0 on a system that does not say it.
			created = if created == nil then time.duration.seconds(0) else duration_since_1970(created),
			accessed = duration_since_1970(accessed),
			modified = duration_since_1970(modified),
		}
	end,
	remove = fs.remove,
	type = fs.file_type,
	mkdir = fs.create_directory,
	link = fs.link,
	symlink = fs.symlink,
	exists = fs.exists,
	listdir = function(path: string): { DirectoryEntry }
		local names_and_types = fs.list_directory(path)
		local entries = table.create(#names_and_types // 2)
		for place = 1, #names_and_types, 2 do
			table.insert(entries, { name = names_and_types[place], type = names_and_types[place + 1] })
		end
		return entries
	end,
	rmdir = fs.remove_directory,
})
