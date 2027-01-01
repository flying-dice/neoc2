# Tell clients what a server cannot do

**Status:** Proposed

## Context

The CLI, the console and MCP come back one after the other ([#20](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/20),
[#38](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/38), [#39](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/39)), and
the operations that they need come in [#35](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/35) to [#37](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/37). So a client
meets servers that have less than it knows, and must not show an action that does not work. Until now, an operation that is not there answered 404 like an app that is not there, but in plain text, or 405
without a body.

## Decision

- **A refusal keeps its shape:** a status, and `{"error":"..."}` with a text for people.
- **`code` is added where a client has to tell apart what has the same status.** The first is `unsupported`, for a path or a method that this server has not. It comes with the usual 404, or with
  405 and `Allow`. A code is written as in `not_found`, and never changes its meaning. Refusals without one stay as they are.
- **Later operations use the same statuses:** 401 without a valid token, 403 for a token that may not do this, 404 for what is not there, 409 for a conflict with something else, and 422 for
  content that cannot work.
- **A list of what the server can do comes with #35,** as part of its read of the server. It names operations as in `GET /api/apps/{app}/logs`, and comes from the same place as the routes, so
  that it cannot differ from them. A client hides what is not in it. The refusal stays, for clients that do not ask and for servers without the list.
- **The API has no version number.** Fields and operations are added, and clients ignore what they do not know. A change that breaks clients gets a new path.
- **Without the token, everything under `/api/` answers 401,** with the same body, whether it is there or not. For a method that a path has not, the header `Allow` still comes along. It shows only
  what the contract says anyway.

## Alternatives

- **501 for what is not there** needs no `code`, but proxies and monitoring count it as a failure of the server.
- **A version number** says how old a server is, but not what it can do. Clients would need a table of versions.
- **Problem details (RFC 9457)** are the standard for this, but change every refusal that the clients of today read.
- **An OpenAPI document** describes more than whether an operation is there. It can still be made from the routes once there are enough operations. For five, [the text](http://pages.beluga-sirius.net/neoc2-docs-9678d1/neocloud-api.html) is shorter, and tests
  run its examples.

## Consequences

- Clients of today notice nothing, as long as they do not depend on the plain text of a path that does not exist.
- Until #35, the only way to find out is to try. That is safe with `GET` only.
- A code is a promise, so each new one needs a reason and a test.
