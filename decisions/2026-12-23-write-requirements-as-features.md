# Write requirements as features

Date: 2026-12-23

## Status

Accepted

## Context

Long intent documents were not read, and nothing checked them.

## Decision

`requirements/` has one page for each product, with its now, next and later. What it does is in `requirements/features/*.feature`, which run as tests.
Features describe what someone gets from neoc, not how we measure ourselves.

Learnings go in `.journal/`.

## Consequences

- A change in behaviour starts in a feature.
- What is planned but not built is marked `@next`, and is left out of the tests.
