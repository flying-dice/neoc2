--!strict
-- `@lute/fs`. Lute's `copy`, `stat` and `watch` are not built yet.
local fs = require("@rust/lute").fs
local with_texts = require("@internal/errors").with_texts

export type FileHandle = { fd: number, err: number }
export type HandleMode = "r" | "w" | "x" | "a" | "r+" | "w+" | "x+" | "a+"
export type FileType = "file" | "dir" | "link" | "fifo" | "socket" | "char" | "block" | "unknown"
export type DirectoryEntry = { name: string, type: FileType }

local open_to_read = with_texts(fs.open_to_read, 0)
local open_to_write = with_texts(fs.open_to_write, 0)
local open_to_read_and_write = with_texts(fs.open_to_read_and_write, 0)
local read = with_texts(fs.read, 0)
local write = with_texts(fs.write, 0)
local close = with_texts(fs.close, 0)
local list_directory = with_texts(fs.list_directory, 0)

-- Rust has one function for each kind of access: `r` only reads, a mode that ends in `+` reads and writes, and any other only writes.
local function open(path: string, mode: string): number
	if mode == "r" then
		return open_to_read(path)
	elseif string.sub(mode, -1) == "+" then
		return open_to_read_and_write(path, mode)
	end
	return open_to_write(path, mode)
end

return table.freeze({
	open = function(path: string, mode: HandleMode?): FileHandle
		return table.freeze({ fd = open(path, mode or "r"), err = 0 })
	end,
	read = function(handle: FileHandle): string
		return read(handle.fd)
	end,
	write = function(handle: FileHandle, contents: string)
		write(handle.fd, contents)
	end,
	close = function(handle: FileHandle)
		close(handle.fd)
	end,
	remove = with_texts(fs.remove, 0),
	type = with_texts(fs.file_type, 0),
	mkdir = with_texts(fs.create_directory, 0),
	link = with_texts(fs.link, 0),
	symlink = with_texts(fs.symlink, 0),
	exists = with_texts(fs.exists, 0),
	listdir = function(path: string): { DirectoryEntry }
		local names_and_types = list_directory(path)
		local entries = table.create(#names_and_types // 2)
		for place = 1, #names_and_types, 2 do
			table.insert(entries, { name = names_and_types[place], type = names_and_types[place + 1] })
		end
		return entries
	end,
	rmdir = with_texts(fs.remove_directory, 0),
})
