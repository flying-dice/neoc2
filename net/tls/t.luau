local net = require("@lute/net")
for _, n in { "self", "leaf", "chain", "old", "tls11", "close", "http", "reset" } do end
for i, n in { "self", "leaf", "chain", "old", "tls11", "close", "http", "reset" } do print(n, pcall(net.client.request, `https://localhost:{18500 + i}/`)) end
