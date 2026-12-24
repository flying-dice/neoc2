# Use the dev container as any other

Date: 2026-12-24

## Status

Accepted. It supersedes [Work in a dev container](2026-12-23-work-in-a-dev-container.md).

## Context

Our dev container had an SSH server, a volume for sign-ins and Git settings of its own, so that agents could live in it. But agents and editors run on
the computer itself, and [dev containers](https://containers.dev) already have ways to reach in from there.

## Decision

The [dev container](../.devcontainer/) has only what builds, tests and measures neoc, on the image that CI uses. We use it only in the ways that dev
containers have as standard: with `devcontainer exec`, or from an editor that supports them. We add no access, sign-ins or scripts of our own.

## Consequences

- A check uses the same tools on every computer as in CI, whatever is installed there. What a check needs goes into the Dockerfile.
- Agents use Git, GitLab and their own sign-ins on the computer. Code in the container cannot read those, unless an editor moves in and brings them.
- The container does not shut an agent in that runs on the computer.
