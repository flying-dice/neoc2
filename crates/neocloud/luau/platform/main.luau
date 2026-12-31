--!strict
--!optimize 1
-- Runs an app with a manifest: first its own file, as a function that `src/platform.rs` has made of that, and then its handler for each request.
-- The app has globals of its own, so nothing that it does to them is seen here.
local http = require("@neocloud-platform/http")
local entry = require("@neocloud-entry")

entry()
http.start()
