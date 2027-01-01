import { mkdtempSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"

const cwd = mkdtempSync(join(tmpdir(), "neoc-hello-"))
const windows = process.platform === "win32"

export default {
  terminal: {
    title: "NeoC2   /   Run your first script",
    cwd,
    command: windows ? ["cmd.exe", "/d", "/q", "/k", "prompt $G$S"] : ["/bin/sh", "-i"],
    env: { PS1: "> ", ENV: "" },
  },
  async run({ terminal, capture }) {
    await capture.caption("Create a folder for your first script")
    await terminal.run("neoc init hello")
    await terminal.waitFor(/Run it with: neoc /, 10000)
    await capture.wait(1400)
    await capture.caption("Run the file from the same folder")
    await terminal.run("neoc hello/main.luau")
    await terminal.waitFor(/^Hello from neoc$/m, 10000)
    await capture.wait(1500)
    await capture.caption("")
    await capture.screenshot("first-script.png")
    await capture.caption("Change the greeting in main.luau")
    await terminal.run(windows
      ? 'echo print("Hello, Sam!")>hello/main.luau'
      : "echo 'print(\"Hello, Sam!\")' > hello/main.luau")
    await terminal.run("neoc hello/main.luau")
    await terminal.waitFor(/^Hello, Sam!$/m, 10000)
    await capture.wait(2000)
  },
  dispose() {
    rmSync(cwd, { recursive: true, force: true })
  },
}
