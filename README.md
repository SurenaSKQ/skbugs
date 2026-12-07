# skbugs

My preferred alternative to complex bug tracker software.

A tiny, schema-driven item tracker for people who keep a TOML file in their
repo to record bugs (and features, and chores). `skbugs` is the front end of
that file: it adds tracking numbers, keeps an event chain per item, and marks
items finished. It is written in Rust and runs on Windows, Linux, FreeBSD, and
OpenBSD wherever a Rust toolchain is available.

One tracker can hold bugs, features, and minor nits side by side.
The tracker file is plain TOML and can also be edited by hand.

The typical workflow that I use it for is having multiple different skbugs toml
files in a project, like one for bugs, one for features, etc.... so that each
category of items can be managed in separate files.

Although you don't actually need to do that if you use tags.

You can really do any workflow you like with this pretty simple setup.

NOTE:

You should supply a SKBUGS_USER envvar to the CLI; some actions record
who is responsible, and it takes it from the USER envvar by default;
which SKBUGS_USER overrides. (see Usage below)

## Using with AI

If you use AI slop for development, there is a file called SKBUGS-AI.md that
provides a rule list for your AI agent of choice.
There is also skills/skbugs which provides a "skill" if your AI agent supports it.

AI auxilliary files courtesy of DeepSeek v4 Flash.

## Requirements and installation

Install Rust 1.85 or newer, then install the CLI from this directory:

```sh
cargo install --path .
```

Cargo also builds a platform-native executable with `cargo build --release`.
On Windows it is named `skbugs.exe`; on Unix-like systems it is `skbugs`.

## Setup

Copy the built `skbugs` executable and `schema.toml` into your repo, or write
your own schema (see below). Run `skbugs` from the repo root. The schema tells
the tool where the tracker file lives and which statuses, tags, and extra
fields are valid.

The tracker file is edited surgically: skbugs only rewrites the parts it
changes, so hand edits, comments, and formatting elsewhere in the file are
preserved.

## Usage

```
./skbugs schema.toml new "Fix crash" -d "happens on start" -t bug,minor
./skbugs schema.toml list
./skbugs schema.toml list -s open
./skbugs schema.toml list -t feature
./skbugs schema.toml show 1
./skbugs schema.toml update 1 "root cause found" -s inprogress -f severity=high
./skbugs schema.toml done 1 "fixed in 0.4.1"
./skbugs schema.toml reopen 1 "came back"
./skbugs schema.toml rm 2
```

Every item gets the next sequential tracking number. Events recorded by
`update`, `done`, and `reopen` include a timestamp and the author from the
`USER` environment variable (`SKBUGS_USER` overrides it).

## Schema

The schema is a TOML file passed as the first argument. Everything the tool
needs to know about the tracker is expressed in it:

```toml
file = "items.toml"              # tracker data file (project-local)
name = "item"                    # optional label used in output

[status]
initial = "open"                 # status of new items
done    = "done"                 # status set by `done`
reopen  = "open"                 # status set by `reopen`
extra   = ["inprogress", "wontfix"]   # statuses allowed via `update -s`

[tags]
allowed = ["bug", "feature", "minor"]  # optional; omit for any tag

[fields]
owner    = "who is responsible"  # extra per-item string fields
severity = "how bad is it"
```

- `file` is required; the others are optional.
- `[tags] allowed` restricts which tags may be used; omit it (or leave it
  empty) to allow any tag.
- `[fields]` adds extra optional string fields, set with `-f name=value` on
  `new` and `update`. Field names must not clash with the built-in keys
  `id`, `title`, `status`, `created`, `description`, `tags`, `events`.
