# 2026-12-29: how others keep versions and go back

**Asked:** the six consultants: we keep the last 10 versions of an app, each with a number that stays. A rollback names one, and starts it as a deployment would.

**Take**
- Node.js and Deno: more than 10, since CI can release ten bad versions in an hour. Cloudflare went
  [from 10 to 100](https://developers.cloudflare.com/changelog/post/2025-09-11-increased-version-rollback-limit/), and Heroku keeps [at least 20](https://devcenter.heroku.com/articles/releases). So 20.
- Go: delete by when a version was live, not by when it was made. Kubernetes had [that bug](https://github.com/kubernetes/kubernetes/pull/97407).
- Deno, Python: a version never changes, and is made live again under its own number, as in
  [Lambda](https://docs.aws.amazon.com/lambda/latest/dg/configuration-versions.html) and [Vercel](https://vercel.com/docs/instant-rollback).
- Five of six: show when a version was live. The list has the last time.
- Python, Lute: only the version that was live before is likely to suit the data. The feature says so, and also that the next deployment ends a rollback.

**Leave**
- Heroku, Kubernetes, Nomad, Render: a new number for each rollback. Then two numbers are the same version, or the old one is gone from the list.
- Node.js: also keep by age. Railway and Deno Deploy delete by age, and then a quiet app has no way back. A count is enough.
- Go: Nomad's [check that the live version is the one I saw](https://github.com/hashicorp/nomad/blob/main/nomad/job_endpoint.go#L607-L616). It can be added later without changing anything.
- Bun, Node.js: a log of each time. It belongs to the logs for operators.
- Python: never use a number again, also after the app was removed. That would need something of the app to stay.
