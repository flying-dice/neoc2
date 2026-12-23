# Change main only through approved merge requests

Date: 2026-12-23

## Status

Accepted

## Context

Several agents work on neoc at once.

## Decision

Everything goes into GitLab as a merge request, and Barricade must approve it. GitHub is a mirror.

## Consequences

- Every change is reviewed, and has a place where its evidence is.
- GitLab does not enforce this yet. A direct push to `main` is still possible.
