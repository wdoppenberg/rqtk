# Workspaces

A repository can hold several requirement trees, each with its own `.rqtk/`: one per service in a monorepo, plus perhaps one for the whole repository. Each tree is complete on its own, with its own IDs, tests, evidence and baselines (`rqtk/<dir>/<version>`). Trees use each other's interfaces through [path sources](interfaces.md#trees-in-the-same-repository).

A **workspace** lists those trees, so that one command checks all of them:

```toml
# .rqtk/workspace.toml, in the top directory of the repository
schema_version = 1
members = [".", "services/*", "third-party/*"]
exclude = ["tests/fixtures/*"]
```

- A `members` entry is a directory relative to the workspace file's directory. `"."` is that directory itself, if it holds a tree too.
- An entry may be a glob over path components, such as `services/*`. A glob takes only the matching directories that hold `.rqtk/config.toml`; a plain path that isn't a tree is [RQ051](../reference/lint-rules.md#rq051).
- `exclude` leaves out directories the members would otherwise take, such as test fixture trees.

`rqtk workspace init` writes the file at the top of the git working tree, listing every tree it finds by its path. Review the list before committing it: remove fixtures, or replace entries with a glob. `rqtk workspace list` shows the members with their project names and ID prefixes.

## Checking every member

```bash
rqtk lint --workspace
rqtk verify --workspace --check --results target/nextest/ci/junit.xml
rqtk coverage --workspace --strict
```

Each runs the command on every member, as if it were run in that member, prints each member's result and then the workspace's own findings, and exits with the highest exit code of any of them. With `--json` the document holds each member's usual document under `members`, so a tool that reads one tree reads a workspace the same way.

`verify --workspace` gives every member the same results files. Each member records the results of its own tests: those in its directory that cite its activities. A tree's tests therefore live inside it; repository-level tests get a tree of their own.

`lint --workspace` also checks what only shows between trees:

- [RQ049](../reference/lint-rules.md#rq049): two members share an ID prefix, so their IDs clash. Give each tree its own `identification.prefix`.
- [RQ050](../reference/lint-rules.md#rq050): a member consumes a tree, through a path source, that isn't a member, so the workspace never checks it.

Without `--workspace`, a command works on one tree and behaves exactly as it does outside a workspace.

## Finding the tree

Without `--repo-root`, rqtk works in the nearest directory at or above the working directory that holds `.rqtk/config.toml`, so commands work from anywhere inside a tree: `rqtk context BIL-SYS-0003` from `services/billing/src/handlers` uses `services/billing`. The search never goes above the top of the git working tree. Outside git it goes at most 16 levels up, and never reaches the home directory.

A tree's `verifies` scan skips every subdirectory that holds another tree, whose tests verify that tree.

In a workspace's top directory that holds no tree, a command that needs one says to use `--workspace` or run in a member, and exits 2. `rqtk init` inside a workspace says whether `members` includes the new tree, and the entry to add if not.
