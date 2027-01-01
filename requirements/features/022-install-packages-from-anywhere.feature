@neoc-install
Feature: Install packages from anywhere
  As a script author
  I want to install a package from a folder, a file, an address or any Git repository
  So that I can use code that is not public on GitHub, as I would with Bun

  I write the source in `loom.config.luau` as in the `package.json` of Bun, and `neoc install SOURCE` does it for me:

  - `file:../pears` is a folder. `neoc install` copies it again when it has changed.
  - `file:../pears.tgz` and `https://example.com/pears.tgz` are archives, with one folder around everything.
  - `git+https://example.com/pears.git#v1.0.0` is a Git repository, with a tag, a branch or a commit in it. Without that, it is the branch that
    the repository starts with.
  - `git+ssh://git@example.com/pears.git` and `git@example.com:pears.git` are the same over SSH.
  - `github:example/pears` is short for `git+https://github.com/example/pears.git`.

  neoc runs `git` for those, so it has the keys and passwords that I have set up for `git` and `ssh`. It never sees or keeps them. A version on
  GitHub, such as `github:example/pears#v1.2.0`, is a [release](009-install-packages.feature). Only a release can have native modules, or an archive
  with its libraries and `SHA256SUMS` beside it, as [`neoc package publish`](036-publish-a-package.feature) writes them.
  A registry is still to come.

  A folder is installed with all files that are in it, apart from those in `.git`, `neoc_packages` and my project, or neoc says why not. As in Git
  and in most archives, a folder without a file in it does not count. A file or folder whose name is not in Unicode is refused. What is neither,
  such as a link, is left out, and `neoc install` names it, whatever it leads to.

  A folder or an archive on a Windows network share is `\\server\share\pears` on the command line and `file:////server/share/pears` in my project,
  as in RFC 8089. A `..` never leads above the share. `file://libs/pears` is still the path `libs/pears`.

  Rule: What neoc does not know says so

    Scenario: A registry
      When I run `neoc install npm:pears`
      Then it exits with status 1
      And stderr contains "neoc does not know the source `npm:pears`"
      And my project is as it was

  Rule: A folder or a file on my computer

    Background:
      Given a folder `libs/pears` with the files:
        | init.luau | return 3 |

    Scenario Outline: I use a folder
      Given a file `main.luau` containing:
        """
        print(require("@pears"))
        """
      When I run `neoc install <folder>`
      Then stdout is "installed file:libs/pears"
      And `loom.config.luau` contains "pears = "file:libs/pears""
      And `neoc.lock` does not contain "checksum"
      When I run `neoc main.luau`
      Then stdout is "3"

      Examples:
        | folder          |
        | ./libs/pears    |
        | file:libs/pears |

    @linux
    Scenario: Names that are not Unicode are refused
      Given two files in `libs/pears` whose names are not Unicode
      When I run `neoc install ./libs/pears`
      Then it exits with status 1
      And stderr contains "`file:libs/pears`: it has a file with a name that is not in Unicode, `a�.luau`"
      And my project is as it was

    @unix
    Scenario: A link is left out, and neoc says so
      Given a link `libs/pears/CLAUDE.md` to `init.luau`
      When I run `neoc install ./libs/pears`
      Then it prints a line containing "warning: neoc left out what is no file or folder in `file:libs/pears`, such as a link: `CLAUDE.md`"
      When I run `neoc install`
      Then stdout is "everything is installed"
      Given a link `libs/pears/more.luau` to `init.luau`
      When I run `neoc install`
      Then it prints a line containing "such as a link: `CLAUDE.md`, `more.luau`"

    @unix
    Scenario: A folder whose only script is a link is refused, and neoc names it
      Given a folder `libs/plums` with the files:
        | notes.md | plums |
      And a link `libs/plums/init.luau` to `../pears/init.luau`
      When I run `neoc install ./libs/plums`
      Then it exits with status 1
      And stderr contains "`file:libs/plums` is not a package: it has no file of Luau, and neoc left out what is no file or folder in it, such as a link: `init.luau`"
      And my project is as it was

    # Linux opens `//tmp/x` as `/tmp/x`. That only stands in for a share of Windows: it shows what neoc writes, not that one is reached.
    @linux
    Scenario: A path that starts with two slashes keeps them
      When I run `neoc install /{project}/libs/pears`
      Then stdout is "installed file:///{project}/libs/pears"
      And `loom.config.luau` contains "pears = "file:///{project}/libs/pears""
      And `neoc.lock` contains "file:///{project}/libs/pears"
      And `@pears` has the entry "return 3"
      When I run `neoc install`
      Then stdout is "everything is installed"

    Scenario: A path starts where I am
      Given `example/figs` has released `v1.0.0` with the files:
        | init.luau | return 1 |
      And I ran `neoc install example/figs`
      When I run `neoc install ./pears` in `libs`
      Then stdout is "installed file:libs/pears"

    Scenario: What I change in the folder is there after the next install
      Given I ran `neoc install ./libs/pears`
      And a folder `libs/pears` with the files:
        | init.luau | return 4 |
      When I run `neoc install --locked`
      Then stdout is "installed file:libs/pears"
      And `@pears` has the entry "return 4"
      When I run `neoc install`
      Then stdout is "everything is installed"

    Scenario: A folder that needs another package now
      Given a folder `libs/plums` with the files:
        | init.luau | return 5 |
      And I ran `neoc install ./libs/pears`
      And a folder `libs/pears` with the files:
        | init.luau        | return require("@plums")                                                                |
        | loom.config.luau | return { package = { name = "pears", dependencies = { plums = "file:../plums" } } } |
      And a file `main.luau` containing:
        """
        print(require("@pears"))
        """
      When I run `neoc install --locked`
      Then it exits with status 1
      And stderr contains "neoc.lock does not fit"
      When I run `neoc install`
      And I run `neoc main.luau`
      Then stdout is "5"

    Scenario: A folder that nothing needs any more is gone
      Given a folder `libs/apples` with the files:
        | init.luau | return 5 |
      And a folder `libs/pears` with the files:
        | loom.config.luau | return { package = { name = "pears", dependencies = { apples = "file:../apples" } } } |
      And I ran `neoc install ./libs/pears`
      And I deleted `libs/apples`
      And a folder `libs/pears` with the files:
        | loom.config.luau | return { package = { name = "pears" } } |
      When I run `neoc install`
      Then it exits with status 0
      And `neoc.lock` does not contain "apples"

    Scenario: An example inside of the package that it uses
      Given a folder `libs/pears/example` with the files:
        | loom.config.luau | return { package = { name = "example" } } |
        | main.luau        | print(require("@pears"))                  |
      When I run `neoc install ..` in `libs/pears/example`
      Then stdout is "installed file:.."
      When I run `neoc install` in `libs/pears/example`
      Then stdout is "everything is installed"
      When I run `neoc main.luau` in `libs/pears/example`
      Then stdout is "3"

    Scenario: A project cannot use itself
      When I run `neoc install .`
      Then it exits with status 1
      And stderr contains "`file:.`: a project cannot use itself"

    Scenario Outline: The folder is gone
      Given I ran `neoc install ./libs/pears`
      And I deleted `libs/pears`
      When I run `neoc <command>`
      Then it exits with status 1
      And stderr contains "`file:libs/pears`: "
      And my project is as it was

      Examples:
        | command          |
        | install          |
        | install --locked |

    Scenario: I remove a folder that is gone
      Given I ran `neoc install ./libs/pears`
      And I deleted `libs/pears`
      And I deleted the line with "pears" in `loom.config.luau`
      When I run `neoc install`
      Then it exits with status 0
      And `.luaurc` does not contain "pears"

    Scenario: An archive
      Given an archive `libs/pears-1.0.0.tgz` with the files:
        | init.luau        | return 6                                                |
        | loom.config.luau | return { package = { name = "pears", version = "1.0.0" } } |
      When I run `neoc install ./libs/pears-1.0.0.tgz`
      Then stdout is "installed file:libs/pears-1.0.0.tgz"
      And `@pears` has the entry "return 6"

    Scenario: A package from elsewhere cannot use what is on my computer
      Given `example/figs` has released `v1.0.0` with the files:
        | loom.config.luau | return { package = { name = "figs", dependencies = { pears = "file:../../libs/pears" } } } |
      When I run `neoc install example/figs`
      Then it exits with status 1
      And stderr contains "`example/figs@v1.0.0`: it uses `file:../../libs/pears`, but only a package that is a folder itself can use what is on this computer"
      And my project is as it was

  Rule: An archive on the web

    Background:
      Given the server has an archive `pears.tgz` with the files:
        | init.luau | return 3 |

    Scenario: I use an address
      When I run `neoc install {server}/pears.tgz`
      Then stdout is "installed {server}/pears.tgz"
      And `loom.config.luau` contains "pears = "{server}/pears.tgz""
      And `@pears` has the entry "return 3"

    Scenario: An archive that has changed is refused until I ask for it
      Given I ran `neoc install {server}/pears.tgz`
      And the server has an archive `pears.tgz` with the files:
        | init.luau | return 4 |
      And I deleted `neoc_packages`
      When I run `neoc install`
      Then it exits with status 1
      And stderr contains "It has changed since it was locked. To take it as it is now, run `neoc install` with its source"
      When I run `neoc install {server}/pears.tgz`
      Then `@pears` has the entry "return 4"

    Scenario: Another address for a package replaces the one that I had
      Given the server has an archive `1/figs.tgz` with the files:
        | init.luau        | return 1                              |
        | loom.config.luau | return { package = { name = "figs" } } |
      And the server has an archive `2/figs.tgz` with the files:
        | init.luau        | return 2                              |
        | loom.config.luau | return { package = { name = "figs" } } |
      And I ran `neoc install {server}/1/figs.tgz`
      When I run `neoc install {server}/2/figs.tgz`
      Then it prints a line containing "`figs` was `{server}/1/figs.tgz`, and is now `{server}/2/figs.tgz`"
      And `@figs` has the entry "return 2"
      And `loom.config.luau` does not contain "/1/figs.tgz"

    Scenario: A token in an address is not shown
      When I run `neoc install {server}/plums.tgz?token=secret`
      Then it exits with status 1
      And stderr contains "`{server}/plums.tgz`: there is no such file"

    Scenario: A password in an address is refused, because the project would have it
      When I run `neoc install https://me:secret@example.com/pears.tgz`
      Then it exits with status 1
      And stderr contains "cannot have a password or a user in it"
      And my project is as it was

  Rule: A Git repository

    Background:
      Given the Git repository `example/pears` has the tag `1.0` with the files:
        | init.luau | return 1 |
      And the Git repository `example/pears` has the tag `2.0` with the files:
        | init.luau | return 2 |

    Scenario Outline: I use a tag, a branch or its start
      When I run `neoc install <source>`
      Then it exits with status 0
      And `loom.config.luau` contains "pears = "<source>""
      And `@pears` has the entry "<entry>"

      Examples:
        | source                                  | entry    |
        | git+{server}/example/pears.git#1.0      | return 1 |
        | git+{server}/example/pears.git#main     | return 2 |
        | git+{server}/example/pears.git          | return 2 |
        | git+{server}/example/pears.git#HEAD     | return 2 |
        | {server}/example/pears.git#1.0          | return 1 |
        | github:example/pears                    | return 2 |
        | git+ssh://git@example.com{folder}/example/pears.git#1.0 | return 1 |
        | git@example.com:{folder}/example/pears.git | return 2 |

    Scenario Outline: Everyone gets the commit that I got, until I ask for a newer one
      Given I ran `neoc install <source>`
      And the Git repository `example/pears` has the tag `3.0` with the files:
        | init.luau | return 3 |
      When somebody else checks out my project and runs `neoc install`
      Then `@pears` has the entry "return 2"
      When I run `neoc install <source>`
      Then `@pears` has the entry "return 3"

      Examples:
        | source                                                   |
        | git+{server}/example/pears.git#main                      |
        | git+ssh://git@example.com{folder}/example/pears.git#main |

    Scenario: A branch, as Lute writes it
      Given my project uses `example/pears@main` as `pears`
      When I run `neoc install`
      Then `@pears` has the entry "return 2"
      When I run `neoc install github:example/pears#1.0`
      Then `@pears` has the entry "return 1"
      And `loom.config.luau` contains "pears = { rev = "1.0", source = "https://github.com/example/pears", sourceKind = "github" }"

    Scenario Outline: What is not there says so
      When I run `neoc install <source>`
      Then it exits with status 1
      And stderr contains "<error>"
      And my project is as it was

      Examples:
        | source                             | error                                        |
        | git+{server}/example/pears.git#4.0 | it has no tag, branch or commit `4.0`        |
        | git+{server}/example/plums.git     | `git+{server}/example/plums.git`: fatal:     |

    Scenario: A native module comes only with a release
      Given the Git repository `example/figs` has the tag `1.0` with the files:
        | init.luau        | return 1                                                                                    |
        | native.luau      | return {}                                                                                   |
        | loom.config.luau | return { package = { name = "figs" }, native = { systems = { "x86_64-unknown-linux-gnu" } } } |
      When I run `neoc install git+{server}/example/figs.git`
      Then it exits with status 1
      And stderr contains "has native modules, and neoc gets those only from a release on GitHub"
      And my project is as it was

  Rule: `@rust/std` can come from anywhere too

    `neoc` has no `@rust` itself. A package with that name is one like any other, and its version need not be the one of `neoc`.

    Scenario Outline: An archive of any version gives scripts `@rust/std`
      Given the server has an archive `rust.tgz` with the files:
        | std.luau         | return "from the archive"                                     |
        | loom.config.luau | return { package = { name = "rust", version = "<version>" } } |
      And a file `main.luau` containing:
        """
        print(require("@rust/std"))
        """
      When I run `neoc install {server}/rust.tgz`
      Then stdout is "installed {server}/rust.tgz"
      And stderr is empty
      When I run `neoc main.luau`
      Then stdout is "from the archive"

      Examples:
        | version   |
        | 0.0.0     |
        | {my neoc} |
