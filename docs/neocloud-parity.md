---
title: Manage apps on a NeoCloud server
description: Find the live version of an app, check a deployment and manage access and releases.
editorial:
  status: existing
  kind: procedure
  section: Running a NeoCloud server
  audience: Server operators
  reviewer: luna
---

# Manage apps on a NeoCloud server

Use the [operator API](neocloud-api.md#connect) to see which version answers requests, check a deployment or change what an app can use. You need the server address and its operator token. The token gives full control of the server. Use a disposable server for the API guide’s examples because they deploy and remove a sample app.

To try an app on your own computer, run [`neocloud dev FOLDER`](command-line.md#run-a-neocloud-app) and open the address it prints.

## To check which version is live

1. Send `GET /api/apps` to list the apps. Find your app by name.
2. Send `GET /api/apps/NAME`, replacing `NAME` with the app name. Check its `state`, `version` and `path`.
3. Send `GET /api/apps/NAME/deployments`. Find the entry marked `"live": true` and compare its version with the one you expect.

If a deployment fails, [read the app log](neocloud-api.md#logs) and check the live version before you retry. A failed startup can leave the working version in service. Writes to SQL and KV during startup persist even if startup fails.

## Pick a task

Use the paths below after `/api/apps/NAME/`.

| To do this | Send this request |
| --- | --- |
| [Deploy an app archive](neocloud-api.md#deploy) | `POST deployments` with a `.tar.gz` archive |
| See the file names and sizes in a version | `GET deployments/VERSION` |
| [Test a version](neocloud-api.md#send-a-test-request) | `POST invoke` |
| [Check recent events](neocloud-api.md#logs) | `GET logs` |
| [Review grants](neocloud-api.md#review-and-change-grants) | `GET access` |
| [Change grants, settings or secrets](neocloud-api.md#settings-and-secrets) | `POST access` |
| [Check a release candidate](neocloud-releases.md) | `GET source`, then `POST preview` to test it |
| [Make a candidate live](neocloud-releases.md) | `POST promote` |
| [Restore a version](neocloud-releases.md#roll-back) | `POST rollback` with the version number |

## Remove an app

`DELETE /api/apps/NAME` removes the app, its grants, settings and secrets. The app database and KV values remain. A successful request returns status 204. Check that the app is absent from `GET /api/apps`.

## Related Topics

- [Check server capabilities](neocloud-api.md#what-a-server-can-do)
- [Run NeoCloud in Docker](neocloud-image.md)
