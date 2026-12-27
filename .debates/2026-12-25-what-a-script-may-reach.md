# 2026-12-25: what a script may reach

The owner asked for a panel of experts to settle open designs, with patterns from established projects and a balanced debate. Seven argued: Go, Node.js
with npm and pnpm, Bun, Deno, Python, Lute with Luau and Roblox, and the first neoc. All were Claude agents, each with one side, and a session led the
debate and drew the conclusion. In a second round, one defended what was built, because nobody else had, and two argued for the two ways to change it. All
three then had to drop their role.

**Not open:** refused by default, consent and not a sandbox, `-A`, and checks when a module loads.

## 1. Does a permission name a module or an ability?

- **Module** (all seven). An ability, such as `read`, needs a list that says it for each function, and one that is missing is a hole. Go's
  [Capslock](https://github.com/google/capslock/blob/main/interesting/interesting.cm) keeps 1,171 lines of it. Node.js
  [missed Unix sockets and `futimes`](https://nodejs.org/en/blog/vulnerability/december-2025-security-releases). Roblox
  [moved functions between its capabilities](https://devforum.roblox.com/t/3228100/117), which broke scripts.
- **Ability** (nobody in the end). A script that only reads can also delete with `@lute/fs`, and people understand "read". Deno's abilities pay off
  through [folders and hosts](https://docs.deno.com/runtime/reference/permissions/), which are checked at each call.

**Outcome:** the module, as built.

## 2. Does a module that only calculates need one?

- **No** (Go, Node.js, Bun, Deno, Lute). Questions about `str` teach people to use `-A`. Deno
  [removed `--allow-hrtime`](https://github.com/denoland/deno/pull/25367), which protected nothing.
- **Yes, for now** (Python, the first neoc). A wrong entry in the list is a silent hole: Python's `rexec`
  [listed `marshal`](https://github.com/python/cpython/blob/2.7/Lib/rexec.py) as safe. To free a module later breaks nobody, but to take it back does.
- The second round looked at the bindings of `@rust/std`: 830 of 863 functions are in eight modules that only calculate. The one who argued for
  "yes" changed sides, because so short a list can be checked.

**Outcome:** no, for a short list of whole modules. What is not on it is refused, and a test shows each function that is added to one
of them.

## 3. What names a native module?

- **Its short name, tied to where it comes from** (Deno, Bun, Python). People type it, and one folder holds one package of a name.
- **Its full source** (Go, Node.js, Lute). A name is not an identity: Bun once let a Git package called `esbuild`
  [inherit trust](https://github.com/oven-sh/bun/pull/25163), and in pnpm a name alone
  [never approves a Git dependency](https://pnpm.io/settings/build#allowbuilds).
- **Its short name alone** (the first neoc). A hash of the library would ask after every build.

**Outcome:** the short name, tied to its source. Two sources with one name are an error, the question and the refusal show the source, and what a person
accepted counts only for that source. A new commit of it does not ask again. Nobody found a way that notices bad code from a good source.

## 4. What if an installed package says what it needs?

- **It is shown, and grants nothing** (Node.js, Bun, Python, Deno for now, the first neoc). A grant is for the whole run, so "allow files for pears"
  would be untrue. npm and pnpm also keep what is approved [with the project](https://docs.npmjs.com/cli/v12/commands/npm-install-scripts).
- **It is a request to confirm when it is installed** (Go, Lute). Otherwise people meet one refusal after the other.

**Outcome:** it grants nothing. `neoc install` prints what the packages say they need, so that a person can add it at once.

## 5. May a project allow itself?

- **It may, as built** (nobody in the first round). Cargo [reads its configuration](https://doc.rust-lang.org/cargo/reference/config.html) from every
  folder above, and it can name a program to run. But neither Cargo nor npm promises to refuse by default, and neoc does so for scripts that
  others wrote. The one who defended this gave it up, and found one more hole: a `neoc.json` that somebody puts into `/tmp`, as with
  [Git](https://github.blog/open-source/git/git-security-vulnerability-announced/).
- **Only once a person has accepted it** (Go, Bun, Python, Lute, the first neoc), as in [direnv](https://github.com/direnv/direnv/blob/master/internal/cmd/rc.go),
  [VS Code](https://code.visualstudio.com/docs/editing/workspaces/workspace-trust), and the first neoc when it runs a package. Against it: people say yes by
  habit, containers forget the answer, and such stores had holes. mise read
  [settings for trust from the project itself](https://github.com/advisories/GHSA-436v-8fw5-4mj8).
- **Only with a flag on each run** (Deno, Node.js), as [`deno -P`](https://docs.deno.com/runtime/reference/deno_json/#permissions). It is simpler, and
  nothing is stored. Against it: people type a flag by habit too, and it accepts silently what is added to the list later.

**Outcome:** only once a person has accepted it. The answer is kept outside of the project, for the path of the file and the names in it, so only
an added name asks again. Without a terminal the file does not count. The question at the terminal stays; only Node.js was against it.

## Not known

How often people say yes without reading. Nobody had a number. Some advisories and pull requests were read in a summary, not in full.

**Corrected after the debate:** the question told the experts that `neoc install` builds native modules, and several warned that build scripts would run
before any permission. neoc does not build them: it downloads libraries that are already built, and runs nothing of a package.

**Decided after the debate:** the owner left out for now what keeps an answer for later runs, and with it the list of a project (question 5), because it
took more code than the rest. neoc asks once per run. The outcome above is where to start when it comes back.
