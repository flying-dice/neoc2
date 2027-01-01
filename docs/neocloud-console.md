# Use the NeoCloud console

`neocloud serve` has a page at `/console/` for deploying apps and looking after them. It is part of the program, so there is nothing to install, and it works without the internet. All that it does goes through [the API](neocloud-api.md), which
explains each operation in full. There is also [a command line](neocloud-cli.md).

## Connect

1. Start the server as in [Deploy apps](../requirements/NEOCLOUD.md#deploy-apps), with `NEOCLOUD_DATABASE_URL` and `NEOCLOUD_API_TOKEN`. To store secrets, it also needs [`NEOCLOUD_SECRET_KEY`](../requirements/NEOCLOUD.md#keep-secrets).
2. Open `/console/` on the server, such as <http://127.0.0.1:8080/console/>.
3. Enter the value of `NEOCLOUD_API_TOKEN`, and choose **Connect**.

Then you see the projects, which are the apps of this server, and whether the server is healthy.

**Whoever has the token can do everything on the server.** The page keeps it only in the memory of the tab. It forgets it when you choose **Disconnect**, reload the page or close the tab, and then asks for it again. Your browser may offer to save it
as a password: decline that on a computer that others use.

### From another computer

The server listens only on its own computer by default, and has no HTTPS. Put something with HTTPS in front of it, or use a tunnel and open <http://127.0.0.1:8080/console/> on your side:

```sh
ssh -L 8080:127.0.0.1:8080 USER@SERVER
```

The page warns you if others on the network could read the token. Anyone who reaches the server can load the page, but it shows nothing without the token.

### Apps share the address of the console

**Apps and the console have the same address**, so a browser treats them as one site. Deploy only apps that you trust, and disconnect before you open one that you do not know. Better still, open it in another browser profile.

The server makes it harder for an app to reach the console. It does not let an app choose how its windows connect to the console, and it answers 403 when a browser asks an app for the script of a service worker, so apps cannot use them.
**This does not isolate the console from apps.** Only separate addresses would:

- It changes nothing that a browser already has. A service worker from before this protection, or from other software at the same address, such as another server on `127.0.0.1:8080`, can stay active. If an app that you do not trust was open at
  this address before, close its tabs, and clear the browser's site data and cached files for the address before you enter the token.
- Apps and the console share what the browser stores for the address. The console keeps no token there, but if your browser has saved the token as a password, it can offer it to a page of an app too.
- It depends on headers, so what is in front of the server must pass them on as they are.

If an app may have seen the token, start the server with another `NEOCLOUD_API_TOKEN`.

## Deploy your first app

1. Choose **New project**, and enter a name such as `hello`.
2. Leave the example as it is, and look at **What this deployment does**. It lists the access that the app requests, which a first deployment grants.
3. Choose **Deploy app**. This can take minutes, so keep the page open. If the name has been taken by then, the server refuses it, and the app that is there stays as it is.

You then see **Version 1 of hello is deployed**, with the state **Running**. The app answers at `/apps/hello/` with `Hello from NeoCloud`.

Instead of the example, you can paste a script, open a `.luau` file, or upload a `.tar.gz` of up to 8 MiB. Pack the contents of the folder and not the folder itself, so that `main.luau` is at the top:

```sh
tar -czf hello.tar.gz -C hello .
```

## Look after an app

Choose a project to open it. Each page shows only what your server can do, so an older server can have fewer of them. New projects, new versions of an app, and test requests to versions that are not live each need an operation that older servers do not have.
Without it, the console does not offer that action, and does not send the older request without the safeguard in its place. A server can have some of these operations without the others. Test requests to the live version need none of them.

| Page | What it is for |
| --- | --- |
| **Overview** | The state, the live version and the last problem |
| **Code** | The files of each version with their sizes, and the source of its Luau scripts. It only reads |
| **Deployments** | The versions that the server keeps, and **Roll back** |
| **Releases** | [Follow the releases](neocloud-releases.md) of a repository on GitHub |
| **Access** | Grants, settings and secrets |
| **Logs** | Deployments, rollbacks, starts, errors and warnings since the server has started |
| **Test request** | Sends a request to any kept version, and shows the answer |

### Deploy a new version

Open the app, and choose **Deploy**. The version before goes on until the new one has started, and stays if it does not start. The form starts empty. A script replaces the whole app, so upload an archive for an app with several files.

**The new version replaces only what was live when you opened the form.** If somebody has removed the app, created it again or changed what is live since, the server refuses the deployment, and nothing changes, even if the name and the version
number look the same. So it never becomes a first deployment, which would grant all that the app requests. Look at the list of projects and at **Deployments**, then open **Deploy** again if you still want to replace what is there.

If the new version requests more than the app has been granted, the server refuses it, and nothing changes. Grant what you accept under **Access**, and deploy it again.

### Roll back

Under **Deployments**, choose the version to go back to, and confirm. The app keeps its current data, grants, settings and secrets. If it follows releases, its automatic updates pause until you resume them.

### Change access

1. Under **Access**, select the grants, and add, replace or remove settings and secrets. Nothing is sent yet.
2. Choose **Review and save**, and read the list of changes. It warns you if the app stops with them.
3. Confirm. The app starts again with the change.

The console never shows a value that the server has, only its name and kind. A secret that you enter leaves the page as soon as it is sent, so enter it again if the server refuses the change.

If the answer is lost, or is a 503, which something in front of the server can also send, **the change can have been made all the same**. The console then says that this is unknown, and lets you change nothing until you choose **Reload**.
That shows the grants and the names, but not whether a new value has arrived. Until you know, treat a withdrawn grant as still in use and a replaced secret as still needed. Before you send a secret again, make sure that this is still the same app.

To replace a credential that is in use, follow [Rotate settings and secrets](../requirements/NEOCLOUD.md#rotate-settings-and-secrets).

### Follow releases

1. Under **Releases**, enter the repository as `owner/name` and the exact name of the `.tar.gz` in each release, and choose **Save source**. This deploys nothing.
2. Choose **Sync now**. The server fetches the release, for which [it has to reach GitHub](neocloud-releases.md#what-the-server-needs-for-github). The rest of the console works without that.
3. Compare the SHA-256, read what the release asks for, and try a page with **Preview**.
4. Choose **Promote**, accept its access, and confirm.

The page does not upload the archive of a release. For a private repository, or a server without access to GitHub, [send it from CI](neocloud-releases.md#send-a-release-from-ci) or with `neocloud sync`. It then waits here like any other.

### Send a test request

**A request to the live version is real**: what the app changes for it stays changed. Any other version runs apart from the app's data, for this request only, and [without a database](neocloud-api.md#send-a-test-request). If that version has become live in the meantime, the server refuses the request, and the app does not get it.

### Remove an app

Choose **Remove** on the page of the app, and confirm. Its versions, release source, grants, settings, secrets and logs are deleted, and nothing brings them back. Its database and its KV values stay, and an app that gets the same name later has them.

## When something goes wrong

| What you see | What to do |
| --- | --- |
| The server did not accept the token | Compare it with `NEOCLOUD_API_TOKEN` of the running server |
| You are asked for the token again | You have reloaded the page, or the server has started with another token |
| The server can't be reached | Check that it runs, and what is in front of it. The list can be out of date until it answers |
| The list may be out of date | The last refresh failed. Choose **Refresh projects** |
| The state is **Failed** | Look at the problem under **Overview**, and at **Logs** for the file and the line. [The reasons](neocloud-api.md#logs) say what to look at |
| A deployment is refused for its access | Grant it under **Access**, and deploy again |
| A new version is refused because the app has changed or is gone | Somebody has changed, removed or recreated it since you opened the form. Look at the projects and at **Deployments**, then open **Deploy** again |
| The name of a new project is taken | Choose another name, or open that project to deploy a new version of it |
| A change was **not confirmed**, or its outcome is unknown, also after a 503 | **Do not repeat it yet.** A second deployment can make another version and run its startup code again. Open or reload **Deployments** first, then compare the live version and the access. For a new project, look whether it is in the list. [The server can have made the change](neocloud-api.md#when-you-do-not-know-what-a-change-did) |
| Logs or test answers hide the app's texts | The app has settings or secrets, and [the server hides them](neocloud-api.md#where-values-are-hidden) |
| A page or an action is missing, or the console says that this server does not offer it | The server does not have the operation. Update it |
| `/console/` answers 404 | The server is from before the console, or runs `neocloud dev`, which has none |

## What it does not do

The console of the original NeoCloud had more pages. Key-value data, SQL, queues, clusters, namespaces, telemetry adapters, templates and webhooks are not here, because this server has no operations for them.
[From the NeoCloud before this one](neocloud-parity.md#where-each-workflow-is) says what to use in their place, where there is something.

To change the console itself, see [its source](../crates/neocloud/console/README.md).
