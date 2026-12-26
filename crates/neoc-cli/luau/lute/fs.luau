--!strict
-- `@lute/fs`. Lute's `copy`, `stat` and `watch` are not built yet.
local fs = require("@rust/lute").fs

export type FileHandle = { fd: number, err: number }
export type HandleMode = "r" | "w" | "x" | "a" | "r+" | "w+" | "x+" | "a+"
export type FileType = "file" | "dir" | "link" | "fifo" | "socket" | "char" | "block" | "unknown"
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
