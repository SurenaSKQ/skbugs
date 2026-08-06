---
name: skbugs
description: Use when working with a project's skbugs item tracker: creating, listing, showing, updating, closing (done), reopening, or deleting tracked items (bugs, features, chores, nits); when a commit or PR references an item id like "item 12" or "#12"; or when the user asks to triage, log, or follow up on tracked items. Not for generic task lists outside a skbugs tracker.
---

# skbugs skill

Drive a project's `skbugs` item tracker from the command line. skbugs is a
schema-driven tracker that manages a plain TOML file per repo (or per schema).
If the project has an `AI-GUIDE.md` or `SKBUGS-AI.md`, read it first; this
skill is the portable reference.

## Discover the schema first

Schema files are TOML files with a `file = "..."` key (usually also a
`[status]` table). Find them:

```sh
rg -l '^file\s*=' --glob '*.toml'
```

Read the relevant schema before acting: it declares the tracker file, the
valid statuses, the allowed tags, and the extra fields. A repo can have
several schemas (e.g. `bugs.toml` and `features.toml`); pass the one for the
tracker you want to touch.

**Always run skbugs from the repo root.** Tracker paths resolve relative to
the current directory; from anywhere else skbugs creates a fresh, empty
tracker instead of touching the real one.

## Command reference

```
skbugs SCHEMA new TITLE [-d DESC] [-t tag,tag] [-f field=value]   # create; next id
skbugs SCHEMA list [-s STATUS] [-t tag,tag]                        # summarize
skbugs SCHEMA show ID                                              # item + event chain
skbugs SCHEMA update ID TEXT [-t tag,tag] [-s STATUS] [-f field=value]
skbugs SCHEMA done ID [TEXT]                                       # close
skbugs SCHEMA reopen ID [TEXT]                                     # back to initial
skbugs SCHEMA rm ID                                                # delete; id not reused
skbugs SCHEMA help
```

- Exit 0 on success; exit 1 with `skbugs: ` message on stderr on error.
- `list` on an empty tracker prints nothing, exits 0 (silence is not an error).
- `new` ignores `-s` (initial status comes from the schema).
- `update -s` accepts only schema-declared statuses (initial, done, reopen,
  extra).
- `-f` names must be declared in the schema's `[fields]`.
- Titles starting with `-` need `--` before them:
  `skbugs SCHEMA new -- "-weird title"`.

## Workflow

1. **Look before you act**: `skbugs SCHEMA list` (or `list -s open`) to avoid
   duplicates and confirm real ids (ids have gaps after `rm`; never assume
   contiguity).
2. **Create**: `new "Title" -d "why/what" -t bug,feature -f owner=name`.
3. **Track progress**: `update ID "what changed, with commit hash" -s inprogress`.
4. **Close**: `done ID "fixed in X (commit abc123)"`. Reopen with `reopen ID "why"`.
5. **Reference ids** as `item N` / `#N` in commits and PRs.
6. **Attribute agent work** by setting the author per invocation:
   `SKBUGS_USER=claude-code skbugs SCHEMA update 12 "..."`.
   Without it, events fall back to the human's `USER` env var.

## Reading data

The tracker TOML is safe to read directly (never hand-edit it for mutations:
that skips the event chain and desyncs ids). Built-in item keys:
`id, title, status, created, description, tags, events`. Each event:
`at` (UTC ISO-8601), optional `who`, optional `status`/`tags` (only when
changed), `text`. Extra keys come from the schema's `[fields]`.

## Gotchas

- Tracker paths are CWD-relative: wrong directory = wrong (or new empty)
  tracker.
- Tag filters are subset matches (`list -t a,b` needs both tags present).
- skbugs has no locking: never run two mutating commands in parallel; queue
  writes if multiple agents share a repo.
- If a change isn't expressible through the CLI (schema, tracker layout),
  propose it to the user rather than editing around the tool.
