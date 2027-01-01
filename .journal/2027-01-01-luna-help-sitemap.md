# Luna review of the NeoC2 Help sitemap

On 2027-01-01 two independent, contextless reader sessions reviewed the proposed navigation in docs/sitemap.md on top of ad7e3b2. Neither exercised a running site, commands or recordings.

The first draft failed. From Help home, Open my first app skipped the Windows release limitation. Fix a problem → I still see the old page covered a rejected change but left two other outcomes unexplained.

The revised plan puts the platform check before the first command, links to supported setup, and routes directly from editing to recovery. Both pages ship together.

A fresh Luna passed both journeys on sitemap blob f0b8db1a25aac9823ec2a8c82174e16c9412b80f.

- Open my first app led the Windows reader to recognise the missing server binary and choose Linux or macOS setup.
- Fix a problem → I still see the old page led the reader to check the saved file, repair a rejected edit or verify the printed URL after a successful reload. The new greeting confirms success.

Other journeys and the built site still require their own reader checks.

## Linked index and first article

After the plan became a linked index, a fresh Luna reviewed sitemap blob 84dcac09dbdb2606113c0f05e0adaf2640ffd0a0. Getting started led to the first script and the Windows limitation in the first app brief. Fix a problem led to stale-page recovery and support. The reviewer distinguished briefs from full drafts. Pass for navigation.

An independent Luna started at Help home and followed Run your first script (article blob 3c506dafee8dd2647f82a17e97a57707012901a4). In a disposable Windows folder with NeoC2 v0.0.2 on PATH, the reader confirmed the screenshot, saw Hello from neoc, edited the script and saw Hello, Sam! on the next run. Pass for the written task and screenshot. The reader did not test installation, video playback or a deployed site.

## VitePress preview

A fresh Luna visited the built site under the project Pages prefix. Help home led to Run your first script, installation, the test section and editor guidance. All five pages returned HTTP 200. The test anchor resolved and the Spotlight PNG decoded at 1440 × 1080. Pass for the local HTTP walkthrough. Live Pages deployment and visual layout remain untested.

## Platform and sharing review

A new Luna approved the rebuilt Home, installation, first script, handover and app release journey after clarification of Apple silicon availability, Linux and Windows build support, and the app release link. This review covered rendered pages only. The proposed shortcut into the hello folder is optional. The handover guide stands alone and uses its own project, so the first script still ends with running and testing the edited file.

## Chapter 1 reader review

A fresh Luna followed Help home to the chapter, checked the Windows, Linux and macOS routes and ran the exercises with NeoC2 v0.0.2 on Windows in a disposable folder. The calculations, variable changes and two-word name worked. Omitting the name produced the line 2 error and status 1. Supplying Jo fixed it. The summary printed Hello, Alex Kim! and exited 0. Pass. Installer execution was outside this review.

A second fresh Luna followed the final chapter cover through the shortcut to lesson 5 and each subsequent lesson to the summary. All returned HTTP 200. Pass for navigation. The author separately checked the 1280 px and 390 px layouts in Spotlight.

A fresh Luna reviewed the installation warnings and access status in the built pages. The reviewer found the shortcut for existing installations, the separate folder option on each platform and the distinction between a running and a stopped app reporting pending false. Both paths passed. This check used rendered documentation only.
