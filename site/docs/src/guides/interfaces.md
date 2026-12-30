# Interfaces across repositories

Systems rarely live alone. A service exposes an API that other systems call, and consumes APIs that other teams own. rqtk lets a **provider** repository mark some of its requirements as interfaces, backed by the definition files it already has (OpenAPI, protobuf, …), and lets a **consumer** repository pin those requirements, keep a reviewed copy, and trace its own requirements to them.

The provider owns the interface. Consumers pin a version of it and never edit it. A constraint a consumer places on the provider ("we need a p99 under 200 ms") stays a consumer requirement that traces to the interface.

## Exposing an interface

Any requirement with an `[interface]` table is an interface. The table is the marker, not the `type`, because type names differ between projects. Each `[[interface.specs]]` entry names a definition file:

```toml
id = "USR-SYS-0007"
title = "Get user"
type = "Interface"
statement = "The user service shall expose GET /users/{id} returning a User."
# …

[[interface.specs]]
format = "openapi"
path = "api/openapi.yaml"
element = "#/paths/~1users~1{id}/get"
```

| Field | Meaning |
|---|---|
| `format` | `openapi`, `protobuf`, `asyncapi`, `jsonschema` or `other` |
| `path` | Repository-relative path. For an entry without an element and a format other than `openapi`, a glob such as `proto/**/*.proto` |
| `element` | The part of the definition the requirement governs. For OpenAPI and AsyncAPI, a JSON pointer (`~1` encodes `/`); free-form otherwise |

Many requirements can share one spec file, each pointing at a different element.

The spec content is part of the requirement's [content hash](../reference/stability.md), so editing the contract puts the requirement under review exactly like editing its statement:

- **OpenAPI 3.0 and 3.1** (YAML or JSON) are parsed. rqtk follows every `$ref`, within the file and to other files, so a contract split across files is complete. It checks that `element` exists, and hashes only that element plus everything it references, in a canonical form. When the element is an operation, the hash also covers what applies to it from outside its own node: parameters declared on the path, `servers`, the document's `security`, and the security schemes the operation or document uses. Changing `GET /users/{id}`, the `User` schema it returns, or the `{id}` parameter declared on the path changes this requirement's hash. Changing an unrelated operation, reformatting, reordering keys or switching between YAML and JSON does not.
- **AsyncAPI 2 and 3** entries with an `element`, such as `#/operations/sendSignedUp` or, in AsyncAPI 2, `#/channels/user~1signedup/subscribe`, are parsed the same way: the element and everything it references, such as its channel and messages, are hashed in a canonical form. The path must name one file. Without an element, an AsyncAPI entry is hashed as whole files, like the formats below.
- **Every other format** is hashed as whole files, with line endings normalised. rqtk doesn't follow imports in these formats, so list every file of a multi-file definition, usually with a glob. A glob skips files your repository's `.gitignore` excludes, so it matches what a commit holds.

`rqtk lint` reports spec paths that match nothing ([RQ032](../reference/lint-rules.md#rq032)), unknown formats ([RQ033](../reference/lint-rules.md#rq033)), an `[interface]` table without specs ([RQ034](../reference/lint-rules.md#rq034)), OpenAPI and AsyncAPI documents it can't parse ([RQ035](../reference/lint-rules.md#rq035)), references to URLs or outside the repository ([RQ036](../reference/lint-rules.md#rq036)) and pointers that don't resolve ([RQ037](../reference/lint-rules.md#rq037)).

Publish a version by tagging a commit, ideally with [`rqtk baseline`](change-control.md#baselines).

### One requirement per operation

`rqtk add-interfaces <spec> --category <CAT>` writes an interface requirement for each operation of an OpenAPI 3 or AsyncAPI 2 or 3 document that no spec entry of the tree names yet:

```console
$ rqtk add-interfaces api/openapi.yaml --category SYS --parent USR-USR-0002
  ✓ Interface requirements for api/openapi.yaml
     └─ created             2
     └─ already named       1
  USR-SYS-0008  GET /users
  USR-SYS-0009  POST /users
```

Each statement reads "The Users interface shall provide the `POST /users` operation as `api/openapi.yaml` specifies it." (`--subject` replaces "The Users interface"), and each has one planned activity for a contract test. Every requirement is Draft: reword the ones whose promise is more than the document says, and delete the ones nobody should trace to. Run the command again after the document changes: it adds only the new operations, and lists the requirements whose element the document no longer has, which `rqtk lint` reports as [RQ037](../reference/lint-rules.md#rq037) too.

## Consuming an interface

> **Only vendor interfaces from providers you trust, and review what you pull in.** Vendored requirements and spec files are written by the provider. rqtk treats them strictly as data: it parses and hashes them, never executes them, escapes their text in reports, and refuses symbolic links, references outside the provider's repository, oversized files and file names containing control characters. But their *content* is still the provider's. `rqtk interfaces add` and `sync` print this warning every time.

Declare the provider under a local alias, then sync it:

```bash
rqtk interfaces add users https://github.com/acme/user-service --ref rqtk/1.4.0
rqtk interfaces sync
git diff -- .rqtk/vendor .rqtk/interfaces.lock   # review, then commit
```

`add` writes the source to `.rqtk/config.toml`:

```toml
[interfaces.users]
git = "https://github.com/acme/user-service"
ref = "rqtk/1.4.0"
```

Only `https://` and SSH (`ssh://…`, `git@host:path`) URLs are accepted. `file://` URLs and local paths need `--allow-file-url`.

`sync` fetches each source at its ref and writes, all or nothing:

```
.rqtk/
  interfaces.lock               ← resolved commit, and the hash of every vendored file
  vendor/users/
    requirements/USR-SYS-0007.toml
    files/api/openapi.yaml      ← every file the specs match or reference
    status.toml                 ← the provider's verification status at that commit
```

`sync` refuses a provider whose interface specs have a problem its own `rqtk lint` would report, such as an element that doesn't resolve, or a `$ref` that runs through a symbolic link. Copying such a spec would vendor a contract that differs from the provider's. If a sync is interrupted while it swaps the new snapshot in, the next `sync` restores the previous one first.

Commit both. `lint` and `coverage` read only these files, so CI needs no network access and no credentials for the provider. `sync <alias>` updates one source and leaves the others alone. `rqtk interfaces list` shows what each alias is pinned to, and `rqtk interfaces remove <alias>` drops a source together with its snapshot.

Pin a tag or a commit SHA. A branch is allowed, but lint warns about it ([RQ042](../reference/lint-rules.md#rq042)) because the same config would mean a different contract tomorrow.

## Tracing to an interface

Link a consumer requirement with `consumes`, qualifying the provider's ID with its alias:

```toml
[trace]
consumes = ["users:USR-SYS-0007"]
```

From then on:

- **Upstream changes are reviewed.** When a sync brings in a different hash for a consumed requirement (its statement, or the part of the spec it governs), every requirement that consumes it becomes **Suspect** with reason `upstream_changed`. Check that it still fits, then [`rqtk review`](change-control.md#review-debt) it. `rqtk impact <base>` lists the consumed interfaces that changed and the requirements downstream of them.
- **Broken links are lint errors.** A link to an undeclared alias ([RQ038](../reference/lint-rules.md#rq038)) or to a requirement the provider no longer exposes ([RQ039](../reference/lint-rules.md#rq039)).
- **The provider's status is visible but not yours.** `context`, `trace`, `graph`, `report` and `coverage` show consumed interfaces as read-only `users:USR-SYS-0007` nodes with the provider's status. That status never counts toward your coverage or `--strict`: your requirement is proven by your tests.

`rqtk context users:USR-SYS-0007` shows a vendored requirement and who consumes it. Commands that change requirements (`review`, `open`, `add-activity`) refuse vendored IDs, and no command except `interfaces sync` and `interfaces remove` writes under `.rqtk/vendor/`.

## Trees in the same repository

A repository can hold several requirement trees, each with its own `.rqtk/`: one per service in a monorepo, for example. One tree consumes another's interfaces through a **path source**:

```sh
cd services/portal
rqtk interfaces add billing --path ../billing
```

```toml
# services/portal/.rqtk/config.toml
[interfaces.billing]
path = "../billing"   # the directory holding the other tree's .rqtk/, relative to this one
```

Both trees are always at the same commit, so a path source has no `ref`, nothing to sync and nothing vendored: every command reads the other tree's interface requirements in place, with their hash and the status that tree computes. Tracing, review debt and `rqtk impact` work as for a repository. `rqtk impact <base>` compares the other tree at `<base>` with its files now.

- The path must be relative and stay inside the git working tree, and the directory must hold a `.rqtk/config.toml` ([RQ047](../reference/lint-rules.md#rq047)). A source with both `path` and `git`/`ref`, or neither, is RQ047 too.
- The other tree is read without its own interface sources, so two trees may consume each other.
- `rqtk interfaces sync` skips path sources, and a vendored snapshot or lockfile entry for one is [RQ041](../reference/lint-rules.md#rq041).

Without `--repo-root`, rqtk works in the nearest directory at or above the working directory that holds `.rqtk/config.toml`, so commands work from anywhere inside a tree: `rqtk context BIL-SYS-0003` run in `services/billing/src` uses `services/billing`. The search never goes above the top of the git working tree; outside git it goes at most 16 levels up and never reaches the home directory. A tree's `verifies` scan skips every subdirectory that holds another tree, since those tests verify that tree.

Each tree is checked on its own. In CI, run the gate in each of them:

```bash
for tree in services/*/; do
  rqtk --repo-root "$tree" lint &&
  rqtk --repo-root "$tree" verify --check --results junit.xml &&
  rqtk --repo-root "$tree" coverage --strict || failed=1
done
exit ${failed:-0}
```

### APIs from outside rqtk

A path source also covers an API whose provider doesn't use rqtk, such as a SaaS API or another team's service. Give it a tree of its own, with a copy of the provider's document and one interface requirement per operation:

```sh
mkdir -p third-party/payments
cp ~/Downloads/payments-openapi.yaml third-party/payments/openapi.yaml
rqtk --repo-root third-party/payments init
rqtk --repo-root third-party/payments add-interfaces openapi.yaml --category SYS
rqtk interfaces add payments --path third-party/payments
```

Requirements then trace to `payments:PAY-SYS-0004`. When the provider publishes a new version, copy it over the old one and run `add-interfaces` again: requirements that consume a changed operation become Suspect, new operations get requirements, and removed ones are listed. The copy is the provider's content, so review its diff before committing, as for a vendored snapshot.

## Cycles and self-references

Two systems may consume each other, for example an API in one direction and a webhook back, and longer rings work the same way. Each side pins the other independently and `sync` never follows a provider's own dependencies, so a cycle can't loop. A change makes Suspect the requirements that consume it and their descendants, just as a changed parent does, and nothing in the repository it came from. It reaches another repository only when a consumer changes *its own* interface and publishes a new version, so nothing echoes back to where it started. Cross-repository cycles are not trace cycles: [RQ017](../reference/lint-rules.md#rq017) only looks at links within one repository.

An alias that points back at the repository itself, or at a fork of it, is almost always a mistake. `sync` warns when the commit a provider resolves to is already in your own history, but still syncs.

## Lint checks on vendored files

`rqtk lint` compares the vendored files with the lockfile and the config, and reports:

- a vendored file edited, added or deleted by hand ([RQ040](../reference/lint-rules.md#rq040));
- a source declared but not synced, synced from a different URL or ref than configured, or vendored but no longer declared ([RQ041](../reference/lint-rules.md#rq041));
- a vendored requirement that can't be read ([RQ043](../reference/lint-rules.md#rq043)).

Vendored requirements are checked against rqtk's built-in schema only, never against your config: the provider's ID scheme and types are its own.
