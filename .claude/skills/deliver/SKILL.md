---
name: deliver
description: Glance's delivery pipeline. Takes a requirement from the owner's words through requirements, design, security review, UX review, implementation with tests, verification (checks plus independent code, security and UX review) and a pull request ready to merge. Use whenever the owner asks for any change to Glance (a feature, behaviour, look or wording, the build or CI, a bug fix), even when they don't mention a process, and when the pipeline reminder says a work item is open and the message continues it ("carry on", "where are we").
argument-hint: "[the requirement, or nothing to continue the open work item]"
---

# Delivering a change to Glance

Every change follows the same stages, so that what is built is what was asked for, fits the
system, is safe with people's computers and passwords, looks like it belongs, and arrives as a
reviewed pull request with green checks. You are the lead: you run the stages in order, hand each
specialist what it needs, bring the owner in when a decision is theirs, write the code yourself,
and report at the end. The specialists are subagents; their documents are the record.

The order is enforced: `node .claude/pipeline/pipeline.mjs` keeps the work item's state and won't
move it on until the current stage's document carries its gate line, and a hook refuses edits to
product source (`src/`, `src-tauri/`, `index.html`, `public/`, `.github/`, package and build
config) before the implement stage. Run `status` when unsure and `advance` when a stage is done.

## Rules for speed

- **One change per work item.** Several unrelated requests become several work items, done one
  after another, each small enough to review in one sitting.
- **The fast track** for small, contained changes (below).
- **Scoped tests while fixing**: after a finding, run only the tests for what you touched
  (`cargo test --lib <module>`, `npm run typecheck`). The full check runs once, at the end of
  verify (the `check` skill).
- **The riskiest part first, reviewed as soon as it is built** (stage 5).
- **Briefs that can't stall**: every specialist writes its heading and `Gate: IN PROGRESS` first
  and saves each section as it goes. A specialist silent for ten minutes is stopped and continued
  with a narrower brief (SendMessage), not restarted.
- **Time estimates from real runs**: quote how long the last run of the same step took, with a
  worst case; when a step must be repeated, give the new total to the finish.

## Starting

1. `node .claude/pipeline/pipeline.mjs status`. If a work item is open and this message is a
   separate request, say so and ask whether to finish, park or cancel the open one first.
2. Work on a branch (`git switch -c wi-nnn-short-name` from an up-to-date `main`); `main` only
   changes through reviewed pull requests.
3. `start "Short title in the owner's terms"`, then write `00-request.md` in the folder it names:
   the owner's request word for word, the date, and any files they gave. Don't tidy it.
4. Tell the owner in two lines that the work item is open and what happens next.

## Running a specialist

Use the Agent tool with the agent's name as `subagent_type` (`product-analyst`,
`systems-architect`, `security-reviewer`, `ux-designer`, `code-reviewer`, `release-engineer`).
Brief it with only what it can't know: the folder, the track, the mode, anything the owner said
since. If an agent type isn't loaded in this session, use `general-purpose` and begin the brief
with "Read `.claude/agents/<name>.md` and act as that role."

A specialist's report is its own account. Before advancing, open the document it wrote and check
the gate line and that the content is about this work item, not a generic one. A reviewer never
reviews work it wrote, and you never write a reviewer's verdict yourself. If the runtime can't
start subagents, say so to the owner and record which reviews did not happen; don't present your
own reading as an independent review.

## The stages

**1. Requirements** (`product-analyst`, "track not decided, recommend one"). Put blocking
questions to the owner (AskUserQuestion, the analyst's wording, recommendation first), then run
the analyst again with the answers. Set the track (`track fast|standard`). Give the owner a
five-line summary. `advance`.

**2. Design** (`systems-architect`). If it asks the owner for a decision, ask now. `advance`.

**3 and 4. Security and UX design reviews**, started together in one message
(`security-reviewer` mode design, `ux-designer` mode design). Security `FAIL` or UX `REJECTED`:
`back design "<finding>"`, the architect resolves it, the objecting reviewer looks again; a second
failure goes to the owner with both positions. `PASS WITH CONDITIONS` / `APPROVED WITH CHANGES`
are passes whose `SEC-n` / `UX-n` items become requirements. `advance` twice.

**Checkpoint before building.** Stop for the owner's go-ahead when the analyst raised a risk flag
(credentials, server identity, sharing permissions, stored data, a new dependency with security
weight, release or signing), when the design changes what existing users see or who can connect
to what, or when a reviewer asked for the owner's decision. Otherwise say in three lines what is
about to be built and carry on.

**5. Implement** (you). Build exactly what `02-design.md` specifies, with every `SEC-n` and
`UX-n`, and the tests its test plan lists. Riskiest part first; as soon as it works and its tests
pass, start `security-reviewer` mode early on that part and carry on while it reviews. A small
deviation from the design: make it and record it. Anything that changes a data shape, a
permission, a flow or a screen: `back design`. Then write `05-implementation.md`:

```markdown
# WI-nnn Implementation: <title>

Gate: READY

## What was built
## Files changed
## Requirements
| Id | Done | How it was checked |
## Deviations from the design
## Tests
```

`advance`.

**6. Verify.** Start together: `code-reviewer`, `security-reviewer` mode code, `ux-designer` mode
verify. Meanwhile check it yourself the way the owner will meet it (browser preview for anything
on screen). A `FAIL` from any of them is a defect: fix it, run the scoped tests, and have that
reviewer check the fix only. When all pass, run the `check` skill once; when it passes add
`Checks: PASS (<what ran>)` to `05-implementation.md`. A failing check is never recorded as a
pass, skipped, or weakened. `advance`.

**7. Release** (`release-engineer`). Commit, push the branch and open a pull request whose body
links the work item folder; the engineer confirms CI and writes `06-release.md`. `advance` when it
reads `Gate: READY TO MERGE`. The owner merges, and decides whether and when to tag a version.

## The fast track

For a fix that restores documented behaviour, or a narrow addition to one area. Never for
anything touching credentials, server identity, sharing permissions, stored data shapes, native
capabilities, a new dependency, or CI and release. Same stages and gates, fewer rounds: design and
both design reviews start together; no early review; one final review round, Low findings fixed
in one batch without a recheck.

## When things don't go to plan

- **The owner changes their mind**: add it to `00-request.md` with the date,
  `back requirements "<what changed>"`, re-run what it affects.
- **The owner says to skip the process**: record their words
  (`node .claude/pipeline/pipeline.mjs bypass "<their words>"`, lapses after four hours), make the
  change on a branch, run the `check` skill, and say afterwards which reviews did not happen.
- **A new session or a long gap**: `status` and the folder's documents are the whole state.
- **Abandoned**: `cancel "<why>"`; the documents stay.
- **The tool says a check failed but you believe the stage is done**: read the check; fix the
  document, never the state file.

## The report to the owner

Plain words: what changed for people; each requirement and whether it is met; what the reviews
decided; assumptions made on their behalf; the pull request and its checks, per platform, and
what wasn't tested where; anything left for later (added to `docs/delivery/BACKLOG.md`).
