import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"

const cwd = mkdtempSync(join(tmpdir(), "neoc-names-"))
const file = join(cwd, "hello", "main.luau")
mkdirSync(join(cwd, "hello"))
const windows = process.platform === "win32"

export default {
  terminal: {
    title: "NeoC2   /   Getting started",
    cwd,
    command: windows ? ["cmd.exe", "/d", "/q", "/k", "prompt $G$S"] : ["/bin/sh", "-i"],
    env: { PS1: "> ", ENV: "" },
  },
  async run({ terminal, capture }) {
    async function show(caption: string, command: string, output: RegExp, png?: string) {
      await capture.caption(caption)
      await terminal.run(command)
      await terminal.waitFor(output, 10000)
      await capture.wait(1500)
      if (png) {
        await capture.caption("")
        await capture.screenshot(png)
      }
    }
    await show("Check the installed version", "neoc --version", /^neoc \d+\./m)
    await show("Run one line of Luau", 'neoc eval "print(6 * 7)"', /^42$/m, "eval.png")
    writeFileSync(file, 'local name = "Sam"\nprint("Hello, " .. name .. "!")\n')
    await show("Use the name saved in the script", "neoc hello/main.luau", /^Hello, Sam!$/m, "variable.png")
    writeFileSync(file, 'local _, name = ...\nassert(name, "Please supply a name")\nprint("Hello, " .. name .. "!")\n')
    await show("Read the name from the command line", 'neoc hello/main.luau "Sam Lee"', /^Hello, Sam Lee!$/m, "input.png")
    await show("Leave out the name and read line 2", "neoc hello/main.luau", /main\.luau:2: Please supply a name/, "error.png")
    await show("Supply the missing name", "neoc hello/main.luau Jo", /^Hello, Jo!$/m, "fixed.png")
  },
  dispose() {
    rmSync(cwd, { recursive: true, force: true })
  },
}
