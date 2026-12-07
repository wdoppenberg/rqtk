---
gate: requirements
scope: all
date: 2026-11-10
commit: 31f05bb
decision: passed-with-actions
reviewers: [Wouter Doppenberg]
baseline:
---

# Requirements review: rqtk

## Scope

- Stakeholders: STK-001 Engineer, STK-002 Coding agent, STK-003 Reviewer, STK-004 Tool builder.
- Needs: NEED-0001 to NEED-0008.
- Root-category requirements (SYS): RQTK-SYS-0001 to RQTK-SYS-0007.
- The 81 CLI, CORE and CLIENT requirements are in scope only for criteria 3 and 6, which concern the system as a whole. Their decomposition is for PDR.

## Entry

- The first gate, so there is no earlier record and no actions carry in.
- No baselines exist (`rqtk baseline --list`), so there is no impact to judge.
- States at entry: SYS-0001 to SYS-0005 and NEED-0001 to NEED-0003 are Approved; SYS-0006, SYS-0007 and NEED-0004 to NEED-0008 are Draft.

## Criteria

| # | Criterion | Verdict | Items |
|---|---|---|---|
| 1 | Every stakeholder raises a need; every need names its stakeholders | met | STK-001: NEED-0001, NEED-0002, NEED-0004 to NEED-0006; STK-002: NEED-0003; STK-003: NEED-0002, NEED-0004 to NEED-0006; STK-004: NEED-0007, NEED-0008 |
| 2 | Every need satisfied by a root-category requirement | met | NEED-0001: SYS-0001, SYS-0004; NEED-0002: SYS-0002, SYS-0004, SYS-0005; NEED-0003: SYS-0003; NEED-0004 to NEED-0006: SYS-0006; NEED-0007, NEED-0008: SYS-0007 |
| 3 | Rationale, verification method and success criteria; lints clean | met | `rqtk lint`: 0 errors and 0 warnings over 100 items |
| 4 | One sentence with shall and a decidable criterion | not met | F-3 (SYS-0001, SYS-0006), F-4 (SYS-0003) |
| 5 | No contradiction, duplication or unasked demand | not met | F-1 (SYS-0002 against SYS-0005), F-2 (SYS-0005), F-5 (SYS-0006 against NEED-0004) |
| 6 | Relied-on behaviour is an interface requirement; consumed behaviour a `consumes` link | not met | F-6 (CLI-0028). Nothing is consumed (`coverage.consumed` is empty) |
| 7 | Every TBD and TBR flagged, with its question in `notes` | met | none open |

## Findings

### F-1 (major) RQTK-SYS-0002: its success criterion contradicts SYS-0005

Criterion 5. SYS-0002's success criteria say "a changed requirement becomes Suspect **until its tests pass again**". SYS-0005 says that rerunning unchanged tests leaves it Suspect "through reruns and commits until its tests change or `rqtk review` records a review". The code follows SYS-0005: `verify_then_edit_makes_requirement_suspect_until_reverified` (VA-SYS-002-01) asserts that "Rerunning the same, unchanged test proves nothing about the new wording".

Proposed action: hand clearing a Suspect requirement to SYS-0005, and set SYS-0002's `success_criteria` to:

> Recorded passes verify, recorded failures fail, and a changed requirement becomes Suspect.

### F-2 (major) RQTK-SYS-0005: its statement is looser than the behaviour

Criterion 5. The statement reads "until tests changed for it pass **or a review is recorded**", so a review alone would clear it. But `review_settles_unchanged_tests_but_not_an_unrun_change` (VA-SYS-005-01) asserts that a review recorded before the tests run again leaves it "Still Suspect": "a review doesn't stand in for running the tests".

Proposed action: set the statement to:

> rqtk shall keep a requirement Suspect after it or anything it derives from changes, until tests changed for it pass, or its tests pass again and a review is recorded.

Set `success_criteria` to match. Before applying this, check that the changed-parent case (`changed_parent_leaves_children_suspect_until_reviewed`) also needs the rerun.

### F-3 (minor) RQTK-SYS-0001, RQTK-SYS-0006: compound statements

Criterion 4.

- SYS-0001: "shall store every requirement, need and stakeholder as a TOML file under `.rqtk/` **and** derive baselines and history from git".
- SYS-0006: "shall let a consumer repository trace … **and** report the consumer requirements affected".

Each joins two behaviours with their own verdicts. The activities already split them: VA-SYS-001-01/02 against 03/04, and VA-SYS-0006-01 covers both.

Proposed action: none at this level. PDR should confirm that the children carry each half separately. Splitting a system requirement this late costs more than it gains.

### F-4 (minor) RQTK-SYS-0003: the criterion does not decide the statement

Criterion 4. "without interactive input or human interpretation of its output" cannot be decided as written. The success criteria cover only part of the statement: "An agent can obtain an item's full context and a change's impact as JSON". They say nothing about "change and verify".

Proposed action: set `success_criteria` to:

> Every command runs without a prompt given its flags, every command that reports data prints JSON with `--json`, and an agent can obtain an item's context and a change's impact, write an item, and record verification evidence through commands alone.

### F-5 (minor) RQTK-SYS-0006: it claims NEED-0004 without demanding it

Criterion 5. NEED-0004 asks for codifying "the interfaces their system exposes, **using the definition formats they already use**". SYS-0006 only demands tracing to "interface requirements published by a provider repository". The definition formats (OpenAPI, protobuf) are demanded one level down, by CORE-0007, CORE-0008, CORE-0009 and others, which also satisfy NEED-0004 directly. So the need is covered by the tree, but not by the root.

Proposed action: add to SYS-0006's statement that a provider marks requirements as interfaces and names their definition files. Alternatively, accept that NEED-0004 is satisfied at the CORE level and drop it from SYS-0006's `satisfies`.

### F-6 (minor) RQTK-CLI-0028: an Interface requirement without an `[interface]` table

Criterion 6. CLI-0028 ("Published JSON schemas") has `type = "Interface"`, and dashboards and agents rely on the schemas it publishes (the 44 files under `schema/`). But it has no `[interface]` table naming them. Other repositories therefore cannot consume it, and lint does not check that the specs resolve.

Proposed action: give CLI-0028 an `[interface]` table whose `[[interface.specs]]` point at `schema/`. A draft table is enough by PDR.

## Decision

Recommended: **failed**, on F-1 and F-2. Both are contradictions in Approved system requirements; the code is correct and the wording is wrong. Both are one-line edits. After applying them, rerun the tests and record `rqtk review` with a note, then hold this gate again. F-3 to F-6 can be actions on a passed record.

On a pass, the gate would move SYS-0006, SYS-0007 and NEED-0004 to NEED-0008 from Draft to Approved.

**Decision (2026-12-07): passed with actions.** F-1 and F-2 were closed before the decision (see Changes), so the gate was not held again. The user decided F-4 to F-6 as below.

Actions:

- F-3: carried into PDR, which checks that the children of SYS-0001 and SYS-0006 carry each half of their statements. Owner: the PDR record (2026-12-07-pdr.md).

## Changes

- F-1 applied, as proposed. SYS-0002 `success_criteria`: "Recorded passes verify, recorded failures fail, and a changed requirement becomes Suspect." SYS-0002 stays Verified, because success criteria are outside the content hash.
- F-2 applied, with wording tightened after reading `rqtk review`. A review clears the unchanged-test and upstream reasons, but a requirement's own rewording still needs its tests to run again. A child whose parent changed keeps the passes recorded for its unchanged wording.
  - Statement: "rqtk shall keep a requirement Suspect after it or anything it derives from changes, until its tests have passed against its current content and either those tests changed for it or a review is recorded."
  - `success_criteria` gained: "a review recorded before the tests of a reworded requirement run again leaves it Suspect."
  - The tests were rerun and recorded, and VA-SYS-005-01 passed. The user recorded `rqtk review RQTK-SYS-0005`, and it is Verified again.
- F-3: no edit; carried into PDR as an action.
- F-4 applied, as proposed. SYS-0003 `success_criteria`: "Every command runs without a prompt given its flags, every command that reports data prints JSON with `--json`, and an agent can obtain an item's context and a change's impact, write an item, and record verification evidence through commands alone." Outside the content hash.
- F-5 applied by rewording SYS-0006 (the first option). Statement: "rqtk shall let a provider repository mark requirements as interfaces specified by the definition files it already uses, let a consumer repository trace its requirements to those interface requirements at a pinned git commit, and report the consumer requirements affected when those interface requirements change." `success_criteria` now begins "A provider marks a requirement as an interface by naming its definition files, and …". It keeps NEED-0004 in `satisfies`. The rewording makes it Suspect until its tests run again and a review is recorded.
- F-6 applied. CLI-0028 has an `[interface]` table with two `jsonschema` specs, `schema/output/**/*.json` and `schema/client/**/*.json`. The input-file schemas (`schema/*.schema.json`) are outside its statement and are raised at PDR. From now on any change to a published schema changes CLI-0028's content hash.
- State changes the gate allows: SYS-0006, SYS-0007 and NEED-0004 to NEED-0008 to Approved, set by the user.
- The tests were rerun and recorded after F-5 and F-6. On 2026-12-07, at the user's request, `rqtk review` was recorded for the 45 requirements this left Suspect: SYS-0006, the 43 of its children whose parent changed, and CLI-0028. Each carries a note saying why it still holds.
