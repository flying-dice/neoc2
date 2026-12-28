local net=require("@lute/net")
local b="127.0.0.1:18350"
local function t(u,h) local ok,e=pcall(net.client.websocket,u,{headers=h}) if not ok then print(u,e) end end
t("ws://"..b.."/conn",{Connection="x"}) t("ws://"..b.."/accept",{Accept="x"}) t("ws://"..b.."/auth",{Authorization="x"}) t("ws://"..b.."/ua",{["User-Agent"]="x"})
t("ws://"..b.."/empty",{X=""}) t("ws://"..b.."/emptyhost",{Host=""}) t("ws://"..b.."/emptyupgrade",{Upgrade=""}) t("ws://"..b.."/emptyaccept",{Accept=" "}) t("ws://"..b.."/emptyconn",{Connection=""})
t("ws://"..b.."/cl",{["Content-Length"]="5"}) t("ws://"..b.."/te",{["Transfer-Encoding"]="chunked"}) t("ws://"..b.."/line",{X="a\r\nY: b"}) t("ws://"..b.."/colon",{["X;"]="a"}) t("ws://"..b.."/zero",{X="a\0b"})
t("ws://"..b.."/a/../b/./c",nil) t("ws://"..b.."/a b?c d",nil) t("ws://"..b.."/ä?ö%C3%b6#f",nil) t("ws://us%40er@"..b.."/u") t("ws://:pw@"..b.."/p") t("ws://u:a%3Ab@"..b.."/p2") t("ws://LOCALHOST:18350/case") t("ws://"..b.."") t("ws:/"..b.."/one") t("ws:///x") t("ws://127.1:18350/short") t("ws://"..b.."/lead ",nil) t(" ws://"..b.."/sp") t("ws://user:p@"..b.."/both",{Authorization="z",Cookie="c"}) t("ws://"..b.."\\back") t("ws://127.0.0.1:018350/z")  t("ws://["..b.."/") t("ws://"..b.."/%2e%2e/x") t("ws://"..b.."/a\1b") t("ws://u;AUTH=x:p@"..b.."/opt")
t("ws://"..b.."/lower",{host="h2",upgrade="u2"})
