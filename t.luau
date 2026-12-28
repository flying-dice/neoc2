local luau=require("@lute/luau")
local text='type Price = number?? | string'
local types=luau.parse(text).root.statements[1].type.types
for i,t in types do print(i,t.separator and t.separator.location.beginColumn) end
print(#(luau.parseExpr('1 -- pears\n -- plums').token.trailingTrivia))
print(pcall(function() return typeof(luau.parseExpr('1 --[[ pears')) end))
for _,s in {"const pears = 3","local function pears() end const function plums() end","type Pears = [[pears]]","type Pears = { [ [[pears]] ]: number }","local x = 1\rlocal y = 2","-- a\rlocal x = 1"} do
 print(s,pcall(function() local r=luau.parse(s) return #r.root.statements, #r.lineOffsets, r.root.statements[1].kind, r.root.statements[1].tag, r.lines end)) end
local s=luau.parse("const pears = 3").root.statements[1]
print(s.localKeyword and s.localKeyword.text, s.localKeyword and #s.localKeyword.leadingTrivia)
local k={} for a,b in s do table.insert(k,a) end table.sort(k) print(table.concat(k," "))
print(pcall(function() return luau.load(luau.compile('return 1 \0 return 2'),"=t")() end))
print(pcall(function() return luau.parseExpr('1 \0 + 2').value end))
for _,p in {-1,0.5,1.9,2^31-1,2^31,math.huge,0/0,"1","x"} do print(p,pcall(function() return luau.span.create({beginLine=1,beginColumn=p,endLine=1,endColumn=1} :: any).beginColumn end)) end
print(pcall(luau.load,luau.compile("return 1"),"=te\0xt"))
print(#luau.parse("type P=number").root.statements)
