// Each step checks the live app or verifies a backup inside an isolated cluster.
export default {
  terminal: {
    title: "NeoCloud   /   Upgrade and recover a server",
    command: ["/bin/sh", "-i"],
    env: { PS1: "$ ", ENV: "" },
  },
  async run({ terminal, capture }) {
    for (const [step, caption] of [
      ["install", "Start on v0.0.2 and save a breakfast order in KV and SQL"],
      ["backup", "Stop writes and back up every app database and login"],
      ["upgrade", "Install the candidate and read the same order"],
      ["recover", "Restore into a fresh cluster and verify the order on v0.0.2"],
    ]) {
      await capture.caption(caption)
      await terminal.run("./demo " + step + " && echo " + step + " verified")
      await terminal.waitFor(new RegExp("^" + step + " verified$", "m"), 90000)
      await capture.wait(3000)
    }
  },
}
