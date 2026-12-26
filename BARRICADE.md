# Review rules for neoc

Enforce the clean-code principles below, on top of the usual review.

- **Blocking:** a violation that this merge request introduces and that you score above 0.5.
- **Advisory:** a violation you score at 0.5 or below.
- Name the principle and the score for both.
- Do not report a violation that has a `TODO: clean-code` marker saying why it was left, or one that was there before.
- Apply the gates on BOUNDARY and PANIC, and the exemptions for tests.
- The sections on when to run the audit, on proportionality and on clearing markers are for authors. Skip them.

## Not a defect

These three are about behaviour. Report them as suggestions, which do not block. Score clean-code violations as above, even where one of the three
applies:

- **A stated limit:** the code at that place, or a document of this merge request, says what does not work and why. Check the statement: if it is
  untrue, or something wrong is offered or done because of the limit, it is a defect.
- **Impossible input to a build tool:** a file or an argument that no tool and no developer would write, such as rustdoc's JSON after a change by
  hand. It comes from the developer, whose code the build runs anyway.
- **A gap in a test** that hides nothing wrong today. It is a defect if you can name what this merge request does wrong and the test lets through.

None of the three applies to what a script can do, to `unsafe` code, or to the memory of a running program. A defect there blocks, even if a
comment, a document or a `TODO: clean-code` marker explains it.

@.claude/skills/clean-code/SKILL.md
