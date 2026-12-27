-- Parses each kind of statement as the first, the last and the only one in each kind of block, and each kind of expression and type in most of the
-- places where one can be. Prints one hash for all sources of a line, of their whole trees: every field with its place, spaces, comments and order, which tables are the same one, and what is
-- frozen. For a source without a tree it is the error. `luau-trees-expected.txt` is what Lute 1.0.0 printed, `luau-trees-differences.txt` where neoc differs, and `lute_reference.rs` compares.
-- To make `luau-trees-expected.txt` again, with Lute 1.0.0 for Linux on x86-64:
--   lute luau-trees.luau >luau-trees-expected.txt
-- To see the trees behind a line that differs, give both programs what is in front of its `=>`: `luau-trees.luau 'f() in do %s end'` prints each source of
-- that line, and its whole tree.
local crypto = require("@lute/crypto")
local luau = require("@lute/luau")
local process = require("@lute/process")

local function dump_name(of: any): string
	local at = of.location
	return `{if of.name then of.name.text else "?"} {at and at.beginLine}:{at and at.beginColumn}`
end

-- Tables get numbers in the order in which this finds them. A key that is the address of a local gets the name of the local.
local function dump(tree: any): string
	local parts, numbers, count = {}, {}, 0
	local function add(value: any)
		if type(value) ~= "table" then
			table.insert(parts, string.format("%q", tostring(value)))
		elseif numbers[value] then
			table.insert(parts, `again {numbers[value]}`)
		else
			count += 1
			numbers[value] = count
			local fields = {}
			for key, inside in value do
				local name = if type(key) == "userdata" then `address of {dump_name(inside)}`
					elseif type(key) == "number" then string.format("%06d", key)
					else tostring(key)
				table.insert(fields, { name, inside })
			end
			table.sort(fields, function(one, other)
				return one[1] < other[1]
			end)
			table.insert(parts, if table.isfrozen(value) then "frozen {" else "{")
			for _, field in fields do
				table.insert(parts, `\n{field[1]}=`)
				add(field[2])
			end
			table.insert(parts, "}")
		end
	end
	add(tree)
	return table.concat(parts)
end

local function dump_of(source: string, parse: (string) -> any): (string, boolean)
	local ok, result = pcall(parse, source)
	return if ok then dump(result) else `error: {result}`, ok
end

local WANTED = process.args[2]
local is_wanted_shown = false

-- One line for several sources, or there would be thousands.
local function show(name: string, sources: { string }, parse: (string) -> any)
	local shown = string.gsub(string.gsub(name, "\n", "\\n"), "\t", "\\t")
	if WANTED then
		if shown == WANTED then
			is_wanted_shown = true
			for _, source in sources do
				print(source, (dump_of(source, parse)))
			end
		end
		return
	end
	local texts, errors = {}, 0
	for _, source in sources do
		local text, ok = dump_of(source, parse)
		if not ok then
			errors += 1
		end
		table.insert(texts, text)
	end
	local digest = crypto.digest(crypto.hash.sha256, table.concat(texts, "\n"))
	local hash = {}
	for place = 0, 7 do
		table.insert(hash, string.format("%02x", buffer.readu8(digest, place)))
	end
	print(`{shown} => {#sources} sources, {errors} errors, {table.concat(hash)}`)
end

local EXPRESSIONS = {
	"nil", "true", "1", "0x1F", "1_000.5e3", "'a'", '"a\\n"', "[[a]]", "[==[a\nb]==]", "`a`", "`a{b}c{d}`", "...", "a", "a.b", "a.b.c", "a:b()", "a[1]",
	"a()", "a(b, c)", "a'b'", "a{b}", "(a)", "((a))", "-a", "not a", "#a", "a + b * c", "a .. b .. c", "a and b or c", "a ~= b", "a // b", "a :: b",
	"if a then b else c", "if a then b elseif c then d else e", "{}", "{ a }", "{ a, b; c }", "{ a = b, [c] = d, e, }", "function() end",
	"function(a, b: c, ...: d): e return a end", "@native function() end", "@[native] function() end", "@[native, checked] function() end",
	"function<T>(a: T): T return a end",
}
local TYPES = {
	"a", "a.b", "a<b>", "a<b, c>", "a<>", "nil", "true", "'a'", "a?", "a??", "a | b", "| a | b", "a & b", "& a & b", "a? | b", "a | b?", "(a)", "()  -> ()", "(a) -> b",
	"(a, b) -> (c, d)", "(a: b, c) -> ...d", "(...a) -> ()", "<T>(T) -> T", "<T...>(T...) -> T...", "{ a }", "{}", "{ a: b }", "{ a: b, c: d; }",
	"{ [a]: b }", "{ read a: b, write c: d }", "{ ['a']: b }", "typeof(a)", "((a) -> b)?", "{ { a } }",
}
local STATEMENTS = {
	"f()", "a.b:c(d)", "local a", "local a = 1", "local a, b = 1, 2", "local a: b = 1", "a = 1", "a, b.c = 1, 2", "a += 1", "a ..= 'b'", "do end", "do f() end",
	"while a do f() end", "repeat f() until a", "if a then f() end", "if a then f() else g() end", "if a then f() elseif b then g() else h() end",
	"for a = 1, 2 do f() end", "for a = 1, 2, 3 do f() end", "for a in b do f() end", "for a, b: c in d, e do f() end", "function f() end",
	"function a.b.c() end", "function a:b() end", "function f<T>(a: T, ...): T return a end", "local function f() end", "@native function f() end",
	"@native local function f() end", "@[native] function f() end", "@[native] local function f() end", "@[native, checked] function f() end",
	"@[native] @checked local function f() end", "@checked @[native] function f() end", "@[deprecated { reason = 'a' }] function f() end",
	"@[ native ] function f() end", "@[native]\nfunction f() end", "type a = b", "export type a = b", "type a<b, c = d> = b", "type a<b...> = b", "type function a() end",
	"export type function a() end",
}
local LAST_STATEMENTS = { "break", "continue", "return", "return a", "return a, b;", "return @[native] function() end" }
local BLOCKS = {
	"%s", "do %s end", "while a do %s end", "repeat %s until a", "if a then %s end", "if a then else %s end", "if a then elseif b then %s else end",
	"for a = 1, 2 do %s end", "for a in b do %s end", "function f() %s end", "local function f() %s end", "local f = function() %s end",
	"f(function() %s end)", "@[native] function f() %s end", "do do %s end end", "do\n\t%s -- a comment\nend", "do --[[ a ]] %s; end",
}

local PLACES_FOR_EXPRESSIONS = {
	"return %s", "local a = %s, %s", "f(%s, %s)", "f { %s, a = %s }", "if %s then end", "for a in %s do end", "a[%s] = %s", "return (%s)", "return `{%s}`",
	"\n return -- a\n %s -- b",
}
local PLACES_FOR_TYPES = {
	"type a = %s", "export type a<b> = %s -- c", "local a: %s = b", "local a: %s, b: %s", "local function f(a: %s, ...: %s): %s end", "return a :: %s",
	"type a<b = %s> = b", "type a = { b: %s, [%s]: c }", "type a = (%s) -> %s", "type a = { %s }", "for a: %s in b do end", "f<<%s>>()", "type a = b\n\n| %s",
}

-- With `what` in place of the first `%s`. Not by `string.gsub`, for which a `%` in `what` means something.
local function with_first(into: string, what: string): string
	local place = string.find(into, "%s", 1, true) :: number
	return string.sub(into, 1, place - 1) .. what .. string.sub(into, place + 2)
end
local function with_each(into: string, what: string): string
	while string.find(into, "%s", 1, true) do
		into = with_first(into, what)
	end
	return into
end
local function in_each(places: { string }, what: string): { string }
	local sources = {}
	for _, place in places do
		table.insert(sources, with_each(place, what))
	end
	return sources
end

for _, block in BLOCKS do
	for _, statement in STATEMENTS do
		show(`{statement} in {block}`, in_each({ block, with_first(block, "%s g()"), with_first(block, "g() %s") }, statement), luau.parse)
	end
	for _, statement in LAST_STATEMENTS do
		show(`{statement} in {block}`, in_each({ block, with_first(block, "g() %s") }, statement), luau.parse)
	end
end
for _, expression in EXPRESSIONS do
	show(expression, { expression }, luau.parseExpr)
	show(`{expression} in a statement`, in_each(PLACES_FOR_EXPRESSIONS, expression), luau.parse)
end
for _, type_text in TYPES do
	show(`the type {type_text}`, in_each(PLACES_FOR_TYPES, type_text), luau.parse)
end
assert(is_wanted_shown or not WANTED, "no line has this in front of its `=>`")
