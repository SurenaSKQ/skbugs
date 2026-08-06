# skbugs: usage guide for AI agents

This guide teaches AI agents how to work with projects that track bugs,
features, and chores using `skbugs`. Humans: copy this file into each project
that uses skbugs (e.g. as `SKBUGS-AI.md`) and reference it from the project's
`AGENTS.md`, or install the accompanying skill (`skills/skbugs/SKILL.md`) so
agents pick it up automatically.

## What skbugs is

`skbugs` is a tiny, schema-driven item tracker. It manages a plain TOML file in
the repo (the *tracker*, e.g. `items.toml`) that stores the items: bugs,
features, chores, whatever. A *schema* TOML file (e.g. `schema.toml`,
`bugs.toml`, `features.toml`) tells skbugs which tracker file to manage and
which statuses, tags, and extra fields are legal.

- Items are called **items**, not bugs, even when they track bugs.
- Every item has a sequential **id** and an **event chain**: each
  `update`/`done`/`reopen` appends a timestamped event, so the file is a small
  audit trail.
- The tracker file is plain TOML. You may **read** it directly; **mutate** it
  through skbugs so the event chain, ids, and formatting stay correct.
- skbugs only rewrites the parts it changes: hand edits, comments, and
  formatting elsewhere in the file survive byte-for-byte.

## Quick start (read this first)

1. **Find the schemas.** Schema files are TOML files containing a `file = "..."`
   key (and usually a `[status]` table). Search with
   `rg -l '^file\s*=' --glob '*.toml'`. Tracker files contain `[[items]]` and
   are not schemas. A repo can have several schemas (e.g. `bugs.toml` and
   `features.toml`), each managing its own tracker file.
2. **Read a schema before touching it.** It tells you the tracker path, the
   valid statuses, the allowed tags, and the extra fields. See the schema
   reference below.
3. **Always run skbugs from the repo root.** Tracker paths are resolved
   relative to the current directory; from the wrong directory skbugs will
   create a fresh, empty tracker instead of touching the real one.
4. **Get state before acting.** `skbugs SCHEMA list` for a summary, `show ID`
   for detail, or read the tracker TOML directly for full fidelity.
5. **Mutate only through skbugs.** Never hand-edit the tracker file to change
   items: that skips the event chain and can desync ids.

## Command reference

Invocation: `skbugs SCHEMA COMMAND [args]`, where SCHEMA is the path to the
schema file (relative to where you run from). Paths to the `skbugs` script
itself and the schema vary per repo; `./skbugs` below assumes both live at the
repo root.

| Command | Purpose |
|---|---|
| `new TITLE [-d DESC] [-t tag,tag] [-f field=value]` | Create an item; it gets the next id. |
| `list [-s STATUS] [-t tag,tag]` | Summarize items; filter by status and/or tags. |
| `show ID` | Full item: fields, description, event chain. |
| `update ID TEXT [-t tag,tag] [-s STATUS] [-f field=value]` | Append an event; optionally change status/tags/fields. |
| `done ID [TEXT]` | Mark finished (the schema's `done` status). |
| `reopen ID [TEXT]` | Move back to the schema's initial status. |
| `rm ID` | Delete an item (ids are never reused). |
| `help` | Print the built-in reference. |

Exit codes and output:

- Success: exit 0. Mutations print a single result line to stdout (e.g.
  `item 3 (open): Fix crash`); `list`/`show` print their tables.
- Failure: exit 1, message on stderr prefixed `skbugs: `.
- `list` on an empty tracker prints nothing but still exits 0: silence is not
  an error.

Details worth knowing:

- `new` never accepts `-s`: new items get the schema's `initial` status.
- `update -s` only accepts statuses the schema declares (initial, done, reopen,
  plus `extra`). Anything else is a hard error.
- `list -t` is a subset match: an item shows only if it has *all* requested
  tags.
- `-f field=value` only works for fields declared in the schema's `[fields]`.
- Pass `--` before the title if it starts with `-`
  (e.g. `skbugs schema.toml new -- "-weird title"`).
- `-t` takes a comma-separated list; tags are free-form strings set by hand.

Example session:

```sh
cd /path/to/project
./skbugs schema.toml list
./skbugs schema.toml new "Search is slow on large repos" -d "repro steps..." -t bug,perf
./skbugs schema.toml show 12
./skbugs schema.toml update 12 "root cause: unindexed query" -s inprogress
./skbugs schema.toml done 12 "fixed in 0.4.1 (commit 9f3e2a1)"
```

## Conventions agents should follow

- **Check for duplicates first.** Run `list` (or `list -s open`) before `new`;
  an existing item is usually cheaper to `update` than a new one is to create.
- **Reference ids in commits and PRs.** Write `item 12` or `#12` (not "bug 12")
  in commit messages, PR descriptions, and `update`/`done` text so the tracker
  and the code cross-link.
- **Write useful event text.** `update ID TEXT` is an audit entry; make TEXT
  explain what changed and why, and include a commit hash when relevant.
- **Attribute your work.** Set `SKBUGS_USER` per invocation so the audit trail
  shows the agent, not the human shell user:
  `SKBUGS_USER=claude-code ./skbugs schema.toml update 12 "..."`.
  Without it, skbugs falls back to the `USER` env var.
- **Use `done`/`reopen` for the open/closed transition, `update -s` for
  intermediate states.** Intermediate statuses must be declared in the schema.
- **Never hand-edit tracker files for mutations.** If the schema has no command
  for what's needed, propose the change to the user instead of editing around
  the tool.
- **Serialize writes.** skbugs has no locking: read-modify-write is unsafe
  under concurrency. Don't run two mutating skbugs commands in parallel; if
  multiple agents share a repo, coordinate or queue mutations.

## Reading the tracker file directly

The tracker is plain TOML and safe to read. Item shape:

```toml
[[items]]
id = 1
title = "Fix crash"
status = "open"
created = "2026-08-06T12:00:00+00:00"
description = "happens on start"
tags = ["bug", "minor"]
severity = "high"            # schema-declared extra field

[[items.events]]
at = "2026-08-06T13:00:00+00:00"
who = "alice"
status = "inprogress"        # present only when this event changed the status
text = "root cause found"
```

Notes:

- `created` and event `at` are UTC ISO-8601 (with `+00:00`), second precision.
- `who` is the author (`SKBUGS_USER`, else `USER`); it may be absent.
- Events carry `status` and/or `tags` only when that event changed them.
- Built-in item keys: `id, title, status, created, description, tags, events`.
  Everything else (e.g. `severity`) comes from the schema's `[fields]`.
- ids are `max(existing) + 1` and never reused after `rm`, so ids can have
  gaps. Always look up by id; never assume contiguity.

## Schema reference (read this first in any repo)

```toml
file = "items.toml"                 # tracker data file (repo-local)
name = "item"                       # label in output, default "item"

[status]
initial = "open"                    # status of new items
done    = "done"                    # status set by `done`
reopen  = "open"                    # status set by `reopen`
extra   = ["inprogress", "wontfix"] # statuses allowed via `update -s`

[tags]
allowed = ["bug", "feature", "minor"] # omit for any tag

[fields]
owner    = "who is responsible"
severity = "how bad is it"
```

- `file` is required; `name`, `[status]`, `[tags]`, and `[fields]` are optional.
- `[tags] allowed` omitted or empty means any tag is allowed.
- Extra fields are plain strings; set them with `-f` on `new` and `update`.
- Field names must not clash with the built-in keys
  `id, title, status, created, description, tags, events`.

## Multiple trackers in one repo

Projects often run several trackers side by side (e.g. `bugs.toml` and
`features.toml` as schemas, each pointing at its own tracker file). Treat each
schema as a separate tracker:

```sh
./skbugs bugs.toml new "Crash on startup" -t bug
./skbugs features.toml new "Dark mode" -t feature
./skbugs features.toml list -s open
```

Check the project's README or AGENTS.md for which schemas exist and what each
is for.

## Troubleshooting

| Symptom | Cause / fix |
|---|---|
| `schema not found: X` | Wrong schema path; run from the repo root or fix the path. |
| Writes land in a fresh empty tracker | You ran from the wrong directory; tracker paths are CWD-relative. |
| `tag 'x' not allowed` | Tag isn't in the schema's `[tags] allowed`; use a listed tag or ask the user. |
| `status 'x' not in schema` | Not in initial/done/reopen/extra; use a declared status. |
| `field 'x' not in schema` | `-f` name isn't declared in `[fields]`; drop it or declare it. |
| `item N: not found` | No such id (ids have gaps after `rm`); run `list` for real ids. |
| Bad TOML in tracker | A hand edit broke the file; skbugs refuses to touch it until fixed. |

## Checklist before you act

- [ ] Found and read the relevant schema(s); know the valid statuses, tags,
      and fields.
- [ ] Running from the repo root so tracker paths resolve correctly.
- [ ] `list`ed first to avoid duplicates and confirm ids.
- [ ] Mutations go through skbugs, never hand-edits of the tracker file.
- [ ] `SKBUGS_USER` set when your events should be attributed to the agent.
- [ ] No concurrent mutating skbugs invocations.
