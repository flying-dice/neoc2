# Work in a dev container

Date: 2026-12-23

## Status

Superseded by [Use the dev container as any other](2026-12-24-use-the-dev-container-as-any-other.md)

## Context

Agents on Windows, macOS and Linux each had tools of their own, so a check could pass on one computer and fail on another, or in CI.

## Decision

Agents do all their work in one [dev container](../.devcontainer/), built on the image that CI uses. [Dev containers](https://containers.dev)
are an open standard, so we need no tool of our own.

## Consequences

- What a project needs goes into the Dockerfile. What an agent installs by hand is gone with its container.
- Sign-ins are kept in a Docker volume. Any code in the container can read them, so they should reach neoc2 only.
