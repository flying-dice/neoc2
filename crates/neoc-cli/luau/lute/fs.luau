--!strict
-- `@lute/fs`. Lute's `copy` is not built yet.
local fs = require("@rust/lute").fs
local task = require("@neoc/task")
local time = require("@lute/time")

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
export type WatchHandle = { close: (self: WatchHandle) -> () }
export type WatchEvent = { change: boolean, rename: boolean }

-- The functions are apart, so that a script can be allowed to read and not to write.
local function open_descriptor(path: string, mode: string): number
	if mode == "r" then
		return fs.open_to_read(path)
	elseif string.sub(mode, -1) == "+" then
		return fs.open_to_read_and_write(path, mode)
	end
	return fs.open_to_write(path, mode)
end

-- An `i64` counts exactly, and becomes a number where that is exact too.
local function duration_since_1970(nanoseconds: any): time.Duration
	local per_second = 1_000_000_000
	return time.duration.create((nanoseconds // per_second):tonumber(), (nanoseconds % per_second):tonumber())
end

return table.freeze({
	open = function(path: string, mode: HandleMode?): FileHandle
		return table.freeze({ fd = open_descriptor(path, mode or "r"), err = 0 })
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
	watch = function(path: string, callback: (filename: string, event: WatchEvent) -> ()): WatchHandle
		local watch = fs.watch.start(path)
		task.defer(function()
			while true do
				local kind, name = fs.watch.next_change(watch)
				if kind == "end" then
					break
				end
				task.spawn(callback, name, { change = kind == "change", rename = kind == "rename" })
			end
		end)
		return table.freeze({
			close = function(_: WatchHandle)
				fs.watch.stop(watch)
			end,
		})
	end,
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
