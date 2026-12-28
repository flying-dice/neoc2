local p=require("@lute/process") local sys=require("@lute/system")
local function show(v) if type(v)=="table" then if v.message then return v.message end if v.stdout then return `{v.ok} {v.exitcode} {v.signal} [{string.gsub(v.stdout,"[\r\n]","~")}] [{string.gsub(v.stderr,"[\r\n]","~")}]` end return "table" end return tostring(v) end
local function t(n,f,...) local r=table.pack(pcall(f,...)) print(n,r[1],show(r[2])) end
local me=p.execPath()
t("cwd",p.cwd) t("home",p.homedir) t("tmp",sys.tmpdir) 
for _,c in {'echo hi','echo "a b"','echo "a" "b"','"C:\\windows\\system32\\cmd.exe" /c echo "x y"','echo a & echo b','echo a^&b','exit 3','exit -1','echo %PEARS%','nosuchprogram','echo a"b','echo \\"x\\" \\','dir /b sub', ' echo lead','echo tab\there'} do t("system "..c,p.system,c) t("env "..c,p.system,c,{env={PEARS="3 4"}}) end
for _,s in {"cmd","cmd.exe","C:\\windows\\system32\\cmd.exe","nosuch","sub/tool.exe","sub"} do t("shell "..s,p.system,'echo "a b"',{system=s}) end
for _,c in {{"cmd","/c","echo","hi"},{"cmd.exe","/c","echo a b"},{"CMD","/c","exit","7"},{"nosuch"},{"sub"},{"sub/tool"},{"sub\\tool.exe"},{"./sub/tool"},{"tool"},{"tool.exe"},{"tool.v1"},{"here"},{"./here"},{"sub/b.bat","1 2"},{"b.bat"},{"b"},{"."},{"sub/"},{"noext"},{"./noext"},{"txt.txt"}} do
 local n=table.concat(c," ")
 t("run "..n,p.run,c) t("cwd sub "..n,p.run,c,{cwd="sub"}) t("path "..n,p.run,c,{env={PATH="sub;C:\\windows\\system32"}}) t("Path "..n,p.run,c,{env={Path="Z:\\tmp\\lutewin\\s\\sub"}})
end
t("bad cwd",p.run,{"cmd","/c","exit"},{cwd="nosuch"}) t("file cwd",p.run,{"cmd","/c","exit"},{cwd="t.luau"})
t("bad utf8",p.run,{"cmd","/c","echo \xff"}) t("bad prog",p.run,{"\xff"}) t("bad env",p.run,{"cmd","/c","exit"},{env={A="\xff"}}) t("bad cwd",p.run,{"cmd","/c","exit"},{cwd="\xff"})
t("envname eq",p.run,{"cmd","/c","set"," X"},{env={["X=Y"]="3"}}) t("env noname",p.run,{"cmd","/c","echo %X%"},{env={[""]="3",X="1",x="2"}})
