// Run in a fresh working directory. See README.md for the Linux fixtures.
const demos: Record<string, { title: string; steps: [string, string, RegExp][] }> = {
  "15": {
    title: "From download to first app",
    steps: [
      ["Install both tools from downloaded release files", "bash install.sh neoc neocloud", /neocloud 0\.0\.2/],
      ["Run the starter script", "neoc init hello && neoc hello/main.luau", /^Hello from neoc$/m],
      ["Make a change and repeat setup", `echo 'print("My edit survived")' > hello/main.luau; neoc init hello`, /Nothing was written/],
      ["The existing file stays intact", "neoc hello/main.luau", /^My edit survived$/m],
      ["Create a working HTTP app", "neocloud init shop", /Start it with/],
      ["Start the app locally", "neocloud dev shop >server.log 2>&1 & sleep 1; cat server.log", /shop is at/],
      ["The generated route answers its first request", "curl -fsS localhost:8080/apps/shop/; echo", /^Hello from NeoCloud$/m],
    ],
  },
  "16": {
    title: "Find and fix a failing test",
    steps: [
      ["Try a calculation without creating a project", "neoc eval 'print(6 * 7)'", /^42$/m],
      ["An empty selection cannot pass by accident", "neoc test; echo exit=$?", /^exit=1$/m],
      ["Pass a value into a test", `echo 'local _, n = ...; assert(n == "7", "expected 7")' > count.luau; cat count.luau`, /^local _, n/m],
      ["A mismatch identifies the file and line", "neoc test count.luau -- 6", /^failed count.luau/m],
      ["A failing test returns a nonzero exit code", "echo status=$?", /^status=1$/m],
      ["Run the same test with the right input", "neoc test count.luau -- 7; echo status=$?", /^status=0$/m],
    ],
  },
  "17": {
    title: "Hand over one file",
    steps: [
      ["Start with a module, a data file and a script", "ls src; cat src/main.luau", /^local _, name/m],
      ["Bundle the module and greeting for another NeoC user", "cd src; neoc bundle main.luau --asset greeting.txt --output ../hi.neoc", /asset +greeting.txt/],
      ["Build a standalone program for everyone else", "neoc build main.luau --asset greeting.txt --output ../hi", /^\.\.\/hi:/m],
      ["Move both files away from the source tree", "cd ..; mkdir inbox; mv hi hi.neoc inbox; cd inbox; ls", /^hi\s+hi.neoc/m],
      ["Run the portable bundle with an argument", "neoc hi.neoc Sam", /^Hello, Sam!$/m],
      ["Remove the CLI from PATH", "PATH=/empty; command -v neoc || echo 'No neoc on PATH'", /^No neoc on PATH$/m],
      ["The standalone file still has its module and data", "./hi Robin", /^Hello, Robin!$/m],
    ],
  },
  "18": {
    title: "Publish and reuse a package",
    steps: [
      ["Catch a missing package manifest", "neoc package check pears", /a package needs one/],
      ["Give the package a name and version", "mv manifest.luau pears/loom.config.luau; cat pears/loom.config.luau", /^return .*pears/m],
      ["Check the package before sharing", "neoc package check pears", /pears 1\.2\.0/m],
      ["Publish a versioned release locally", "neoc package publish --output releases pears", /^published pears/m],
      ["Install the archive in a fresh project", "mkdir buyer; cd buyer; neoc install ../releases/pears-1.2.0/pears.tar.gz", /^installed file:/m],
      ["Use the installed function from a script", `echo 'print(require("@pears")(3))' > main.luau; neoc main.luau`, /^3 ripe pears$/m],
    ],
  },
  "19": {
    title: "Keep serving through a broken edit",
    steps: [
      ["Start one local development server", "neocloud dev shop >server.log 2>&1 & pid=$!; echo PID=$pid", /^PID=\d+/m],
      ["Check the original response", "url=localhost:8080/apps/shop/; curl -sS $url; echo", /^Hello from NeoCloud$/m],
      ["Save a new response", "sed -i 's/Hello from NeoCloud/Shop open/' shop/main.luau; tail -2 shop/main.luau", /^\s*return "Shop open"/m],
      ["The next request sees the edit", "curl -sS $url; echo", /^Shop open$/m],
      ["Save a broken version and read the error", `echo 'error("bad edit")' > shop/main.luau; sleep 1; tail -3 server.log`, /last version that worked/],
      ["The previous version still answers", "echo Live: $(curl -sS $url)", /^Live: Shop open$/m],
      ["Restore a valid handler with a new response", "sed 's/Hello from NeoCloud/Back online/' original > shop/main.luau; tail -2 shop/main.luau", /^\s*return "Back online"/m],
      ["The same process serves the repaired app", "kill -0 $pid && echo PID=$pid $(curl -sS $url)", /^PID=\d+ Back online$/m],
    ],
  },
}
const demo = demos[process.env.TICKET!]
if (!demo) throw new Error("Choose a ticket with TICKET")
export default {
  terminal: {
    title: "NeoC2   /   " + demo.title,
    command: ["/bin/sh", "-i"],
    env: { PS1: "$ ", ENV: "" },
  },
  async run({ terminal, capture }) {
    for (const [caption, command, expected] of demo.steps) {
      await capture.caption(caption)
      await terminal.run(command)
      await terminal.waitFor(expected, 7000)
      await capture.wait(1450)
    }
    await capture.wait(1500)
  },
}
