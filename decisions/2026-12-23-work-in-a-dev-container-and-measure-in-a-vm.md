# Work in a dev container, and measure in a throwaway VM

Date: 2026-12-23

## Status

Proposed

## Context

Agents on Windows, macOS and Linux each had tools of their own, so a check could pass on one computer and fail on another, or in CI. Times came from
whatever system the agent was on, with whatever earlier work had left running there.

## Decision

Agents do all their work in one [dev container](../.devcontainer/), built on the image that CI uses. [Dev containers](https://containers.dev)
are an open standard, so we need no tool of our own.

Times come from the same container inside a new VM, which is [destroyed after the measurement](../bench/isolate/). One Vagrantfile makes it with
Hyper-V on Windows and with VirtualBox on macOS and Linux. On Windows, VirtualBox would run on top of Hyper-V, which Docker Desktop needs, and
there it is [twice as slow and three times as noisy](../.journal/2026-12-23-noise-of-containers-and-vms.md).

## Consequences

- What a project needs goes into the Dockerfile. What an agent installs by hand is gone with its container.
- Sign-ins are kept in a Docker volume. Any code in the container can read them, so they should reach neoc2 only.
- A VM has only pushed commits and no sign-in, so nothing is lost with it.
- A VM starts clean, but [does not keep out](../.journal/2026-12-23-noise-of-containers-and-vms.md) what else the computer does. So we compare
  alternating runs by their median, on a quiet computer, and trust instruction counts over times.
- Where no VM can run, as in most cloud sessions, agents count instructions and do not report times.
- Times from an ARM Mac do not compare with those from x86-64. Our pinned Lute and Go, and the recorded instruction counts, are for x86-64 only.
