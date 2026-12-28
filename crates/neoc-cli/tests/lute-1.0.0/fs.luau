-- Prints what `@lute/fs` gives in each mode, for each kind of file, for wrong arguments and at odd places, a line for each.
-- `fs-expected.txt` is what Lute 1.0.0 printed, `fs-differences.txt` where neoc differs, and `lute_reference.rs` compares. To make
-- `fs-expected.txt` again, with Lute 1.0.0 for Linux on x86-64, run it in a new folder, because it makes `5` and `7` there and removes them:
--   folder=$(mktemp -d) && cp fs.luau "$folder" && (cd "$folder" && lute fs.luau) >fs-expected.txt
-- Never copy to `/dev/null` or another device here: Lute removes the target when a copy fails, which root may do.
local fs = require("@lute/fs")
local process = require("@lute/process")
local system = require("@lute/system")
local task = require("@lute/task")

assert(not fs.exists("5") and not fs.exists("7"), "Run this in a new folder: it removes `5` and `7`.")

local root = `{system.tmpdir()}/neoc_fs_{math.random(2 ^ 30)}`
local as_pattern = string.gsub(root, "%p", "%%%0")
fs.mkdir(root)
local file, missing = `{root}/file`, `{root}/missing`

local function shown(...: any): string
	local texts = {}
	for place = 1, select("#", ...) do
		local value = select(place, ...)
		texts[place] = if type(value) == "string" then string.gsub(string.gsub(value, as_pattern, "ROOT"), "\n", "\\n")
			elseif type(value) == "userdata" then "a handle"
			elseif type(value) == "table" then "a table"
			else tostring(value)
	end
	return table.concat(texts, ", ")
end
local function show(name: string, action: (...any) -> ...any, ...: any)
	print(`{shown(name)} => {shown(pcall(action, ...))}`)
end
local function put(path: string, text: string)
	local handle = fs.open(path, "w")
	fs.write(handle, text)
	fs.close(handle)
end
local function get(path: string): string
	if not fs.exists(path) then
		return "nothing"
	end
	local handle = fs.open(path)
	local text = fs.read(handle)
	fs.close(handle)
	return text
end

-- All of up to three letters. Lute has a meaning for each.
local modes, of_last = { "" }, { "" }
for _ = 1, 3 do
	local longer = {}
	for _, mode in of_last do
		for _, letter in { "r", "w", "x", "a", "+" } do
			table.insert(longer, mode .. letter)
		end
	end
	of_last = longer
	table.move(longer, 1, #longer, #modes + 1, modes)
end
for _, mode in modes do
	for _, before in { false, "abcdef" } do
		if fs.exists(file) then
			fs.remove(file)
		end
		if before then
			put(file, before)
		end
		local ok, handle = pcall(fs.open, file, mode)
		local results = { shown(ok, handle) }
		if ok then
			table.insert(results, shown(pcall(fs.write, handle, "XY")))
			table.insert(results, shown(pcall(fs.read, handle)))
			table.insert(results, shown(pcall(fs.write, handle, "Z")))
			fs.close(handle)
		end
		table.insert(results, get(file))
		if fs.exists(file) then
			table.insert(results, tostring(fs.stat(file).permissions.readonly))
		end
		print(`"{mode}" {if before then "with" else "without"} a file => {table.concat(results, "; ")}`)
	end
end
fs.remove(file)

local function entries(path: string): string
	local names = {}
	for _, entry in fs.listdir(path) do
		table.insert(names, `{entry.name}:{entry.type}`)
	end
	return table.concat(names, " ")
end
put(file, "text")
fs.mkdir(`{root}/folder`)
put(`{root}/folder/inside`, "")
show("symlink", fs.symlink, "file", `{root}/link`)
show("symlink nowhere", fs.symlink, "absent", `{root}/nowhere`)
show("symlink folder", fs.symlink, `{root}/folder`, `{root}/to_folder`)
show("link", fs.link, file, `{root}/second`)
for _, name in { "Z", "a", "B", "_", "ä", "é", "10", "9", ".hidden" } do
	put(`{root}/{name}`, "")
end
show("listdir", entries, root)
show("listdir empty", entries, `{root}/folder`)
show("listdir file", entries, file)
show("listdir missing", entries, missing)
show("listdir link", entries, `{root}/to_folder`)

local kinds = { file, `{root}/folder`, `{root}/link`, `{root}/nowhere`, `{root}/to_folder`, `{root}/second`, missing }
for _, path in { "", `{file}/x`, `{root}/folder/`, `{file}/` } do
	table.insert(kinds, path)
end
for _, path in kinds do
	show(`type {path}`, fs.type, path)
	show(`exists {path}`, fs.exists, path)
	show(`stat {path}`, function()
		local about = fs.stat(path)
		-- The size of a folder is up to the file system.
		local size = if about.type == "file" then about.size else ""
		local is_frozen = table.isfrozen(about) or table.isfrozen(about.permissions)
		return about.type, size, about.permissions.readonly, is_frozen, typeof(about.created), typeof(about.accessed)
	end)
	show(`copy {path}`, function()
		fs.copy(path, `{root}/copy`)
		local text = get(`{root}/copy`)
		fs.remove(`{root}/copy`)
		return text
	end)
	show(`copy to {path}`, function()
		put(`{root}/source`, "new")
		fs.copy(`{root}/source`, path)
		return get(path), get(file)
	end)
	put(file, "text")
	for _, name in { "missing", "absent" } do
		if fs.exists(`{root}/{name}`) then
			fs.remove(`{root}/{name}`)
		end
	end
end
show("symlink to itself", fs.symlink, "round", `{root}/round`)
for _, name in { "type", "exists", "stat", "listdir", "open" } do
	show(`{name} round`, (fs :: any)[name], `{root}/round`)
end
fs.remove(`{root}/round`)
for _, name in { "file", "link", "second" } do
	show(`copy to {name}, which is the file itself`, function()
		fs.copy(file, `{root}/{name}`)
		return get(file)
	end)
end

local names = { "open", "close", "read", "write", "remove", "stat", "exists", "type", "link", "symlink", "copy", "mkdir" }
table.insert(names, "listdir")
table.insert(names, "rmdir")
for _, name in names do
	local action = (fs :: any)[name]
	show(`{name}()`, action)
	show(`{name}(nil)`, action, nil)
	show(`{name}(nil, nil)`, action, nil, nil)
	show(`{name}(\{})`, action, {})
	-- A number is a text for Lute.
	show(`{name}(7)`, action, 7)
	if name == "mkdir" then
		fs.rmdir("7")
	end
	show(`{name}(5, 5)`, action, 5, 5)
	if name == "symlink" then
		fs.remove("5")
	end
	show(`{name}(5, nil)`, action, 5, nil)
	show(`{name}(5, 5, 5)`, action, 5, 5, 5)
	show(`{name}(missing, \{})`, action, missing, {})
	show(`{name}(vector, "")`, action, vector.create(1, 2, 3), "")
	show(`name of {name}`, debug.info, action, "n")
end
do
	local handle = fs.open(file, "r+")
	show("handle", function()
		return type(handle), typeof(handle), getmetatable(handle :: any), handle == handle
	end)
	show("handle.fd", function()
		return (handle :: any).fd
	end)
	show("handle.fd = 1", function()
		(handle :: any).fd = 1
	end)
	show("length of a handle", function()
		return #(handle :: any)
	end)
	show("tostring", string.gsub, tostring(handle), "%x%x%x%x+", "X")
	show("write number", fs.write, handle, 5)
	show("write nil", fs.write, handle, nil)
	show("write nothing", fs.write, handle)
	show("write empty", fs.write, handle, "")
	show("read more", fs.read, handle, 1, 2)
	show("read end", fs.read, handle)
	show("write zero bytes", fs.write, handle, "\0\0")
	show("close more", fs.close, handle, 1)
	show("then", get, file)
	local reading = fs.open(file)
	show("write empty to a file open to read", fs.write, reading, "")
	show("write to a file open to read", fs.write, reading, "a")
	fs.close(reading)
	local folder_opened, folder = pcall(fs.open, `{root}/folder`)
	assert(folder_opened)
	show("read a folder", fs.read, folder)
	fs.close(folder)
end
for size = 4094, 4098 do
	local text = string.rep("ab", size)
	put(file, text)
	show(`size {size}`, function()
		return get(file) == text, fs.stat(file).size
	end)
end

-- What others do meanwhile. They end in any order.
local order = {}
for place = 1, 3 do
	task.defer(function()
		table.insert(order, `begin {place}`)
		fs.exists(file)
		table.insert(order, "end")
	end)
end
table.insert(order, "main")
task.wait(0.2)
print(`order => {table.concat(order, ", ")}`)
show("wrong arguments in sort", table.sort, { 1, 2 }, function()
	return (fs.exists :: any)({})
end)

-- Times before 1970, and those that do not fit into 32 bits.
local function run(...: string)
	assert(process.run({ ... }).ok)
end
for _, time in { "1960-03-04 05:06:07.123456789", "1969-12-31 23:59:59.5", "2040-05-06 07:08:09", "2200-01-01" } do
	run("touch", "-d", `{time} UTC`, file)
	show(`time {time}`, function()
		local modified = fs.stat(file).modified
		return tostring(modified), modified:toSeconds(), modified:subsecnanos()
	end)
end

-- A copy has the permissions of the file and when it was read last, but was changed just now.
for _, mode in { "4755", "2755", "1777", "444", "640" } do
	local copy = `{root}/copy{mode}`
	put(copy, "longer than text")
	-- With content, Linux takes the 4 and the 2 away again, unless the administrator copies it.
	put(file, if #mode == 4 then "" else "text")
	run("chmod", mode, file)
	run("touch", "-d", "2001-02-03 04:05:06.789 UTC", file)
	show(`copy with {mode}`, function()
		fs.copy(file, copy)
		local about = fs.stat(copy)
		local listed = process.run({ "stat", "-c", "%a", copy }).stdout
		return listed, about.permissions.readonly, tostring(about.accessed), about.modified > about.accessed, about.size
	end)
	run("chmod", "644", file)
end

show("rmdir full", fs.rmdir, `{root}/folder`)
show("rmdir file", fs.rmdir, file)
show("rmdir link", fs.rmdir, `{root}/to_folder`)
show("remove folder", fs.remove, `{root}/folder`)
show("remove missing", fs.remove, missing)
show("remove link", fs.remove, `{root}/to_folder`)
show("mkdir there", fs.mkdir, `{root}/folder`)
show("mkdir deep", fs.mkdir, `{missing}/a`)
show("mkdir below file", fs.mkdir, `{file}/a`)
show("link there", fs.link, file, `{root}/a`)
show("link folder", fs.link, `{root}/folder`, `{root}/b2`)
show("link missing", fs.link, missing, `{root}/b2`)
show("symlink there", fs.symlink, file, `{root}/a`)
show("zero byte", fs.exists, `{file}\0/a`)
show("zero byte in mode", function()
	fs.close(fs.open(file, "r\0q"))
end)
show("long name", fs.mkdir, `{root}/{string.rep("a", 300)}`)
show("long name in stat", fs.stat, `{root}/{string.rep("a", 700)}`)

fs.remove(`{root}/folder/inside`)
fs.rmdir(`{root}/folder`)
for _, entry in fs.listdir(root) do
	fs.remove(`{root}/{entry.name}`)
end
show("clean", fs.rmdir, root)
