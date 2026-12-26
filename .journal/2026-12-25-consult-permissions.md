# 2026-12-25: what a script may reach

**Asked:** the consultants for Go, Node.js, Bun, Deno, Python and Lute, about permissions for abilities, refused by default, given by a flag, without a
question in the terminal. In our draft one permission `files` was for reading and writing.

**Take**
- Refuse by default, from the start. Nobody objects. [Bun](https://github.com/oven-sh/bun/issues/6617) has had an open request for permissions since 2023.
- Reading and writing apart, as in [Deno](https://docs.deno.com/runtime/reference/permissions/) and [Node.js](https://nodejs.org/api/permissions.html).
  Four of six object to one `files`, and to split it later would break every command line.
- No question. Deno's was faked by scripts ([CVE-2023-22499](https://github.com/advisories/GHSA-mc52-jpm2-cqh6)).
- An error with the exact flag, against the habit of `--allow=all`.
- Say what is as good as full trust: who can write files can change one that runs later.

**Leave**
- Folders and hosts for now. Checks of paths had holes, such as
  [through links in Node.js](https://nodejs.org/en/blog/vulnerability/december-2025-security-releases).
- Permissions in a file of the project (Deno, Node.js): the project would allow itself what it wants.
- Node.js's [audit](https://nodejs.org/api/cli.html#--permission-audit), which lists all that a script needs in one run. Useful later.
- A set of permissions for each module: Node.js [removed](https://github.com/nodejs/node/pull/52583) its policies.

**Not known:** how many people use Deno with everything allowed. Nobody had a number.
**Decided:** first abilities, as above. Then the owner chose the way of the first neoc over this advice:
[modules by name](../decisions/2026-12-25-allow-scripts-modules-by-name.md), a question at the terminal, and `neoc.json` in the project.
A [debate](../.debates/2026-12-25-what-a-script-may-reach.md) later agreed, except for that file: it now counts only once a person has accepted it.
