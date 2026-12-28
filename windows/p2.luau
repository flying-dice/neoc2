local p=require("@lute/process") local sys=require("@lute/system")
local function show(v) if type(v)=="table" then return v.message or "table" end return if type(v)=="string" then string.format("%q",v) else tostring(v) end
local function t(n,f,...) local r=table.pack(pcall(f,...)) print(n,r[1],show(r[2])) end
local function get(n) t("get "..n,function() return p.env[n] end) end
local function set(n,v) t("set "..n.."="..tostring(v),function() p.env[n]=v end) get(n) end
for _,n in {"PATH","path","Path","=Z:","=C:","=","","A=B","NOSUCH","USERPROFILE","\xff"} do get(n) end
set("PEARS","3") get("pears") set("pears","4") get("PEARS") set("Pears",nil) get("PEARS") set("NOSUCH",nil) set("",nil) set("","x") set("=X","1") set("=X",nil) set("A=B","1") set("A=B",nil) set("E","") set("U","äöü€😀") set("B","\xff") set("\xff","1") set("L",string.rep("x",5000))
local names={} for k,v in p.env do table.insert(names,k) end table.sort(names) print(table.concat(names,"|"))
local function tmp() t("  tmp",sys.tmpdir) end
for _,v in {"/plums/","plums","C:\\plums\\\\","C:\\","C:","C:/a/b/","x\\..\\y\\",""," ","\\\\srv\\share\\","Z:\\tmp"} do set("TMP",v) tmp() end
set("TMP",nil) tmp() set("TEMP","D:\\t") tmp() set("TEMP",nil) tmp() set("USERPROFILE","C:\\me\\") tmp() 
for _,v in {"C:\\me\\","ab","abc","","rel"} do set("USERPROFILE",v) t("  home",p.homedir) end
set("USERPROFILE",nil) t("  home",p.homedir) tmp()
