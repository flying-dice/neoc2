local process = require("@lute/process")
local a = process.args[2]
if a=="1" then process.env.SHELL = "" print(process.system("echo $0").stdout) end
if a=="2" then process.env.SHELL = nil print(process.system("echo $0").stdout) end
if a=="3" then print(process.run({"cat"}).stdout) end
if a=="4" then print(process.run({"cat"},{stdio="none"}).ok) end
if a=="5" then print(#process.run({ "sh", "-c", "head -c 3000000 /dev/zero; head -c 2000000 /dev/zero >&2" }).stdout) end
