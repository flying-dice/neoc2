# Audit changes for clean code

Date: 2026-12-23

## Status

Accepted

## Context

The old neoc had many skills for how to work. The clean-code audit is the one we want now.

## Decision

Each change is audited with the `clean-code` skill before every commit and before every push. This is guidance, not a hook.

The text comes from the review page of the `fd-build` skill.

## Consequences

- Of what scores above 0.5, a change fixes what it brought in, and marks the rest where it is, with its score. Lower scores are only reported.
- The other skills of the old neoc stay out until we need them.
