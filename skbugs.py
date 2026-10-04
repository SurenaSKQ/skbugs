#!/usr/bin/env python3
# SPDX-License-Identifier:0BSD
# Copyright (C) 2026 by Surena Karimpour Ghannadi suren.karimp@gmail.com
# This work is subject to the terms of the 0BSD public license.

"""skbugs: tiny schema-driven item tracker.

Usage:
  skbugs SCHEMA COMMAND [args]

Commands:
  new TITLE [-d DESC] [-t tag,tag] [-f field=value]
      Report an item and assign it the next tracking number.
  list [-s STATUS] [-t tag,tag]
      List items (all statuses by default), optionally filtered.
  show ID
      Print the item and its full event chain.
  update ID TEXT [-t tag,tag] [-s STATUS] [-f field=value]
      Append an event to the item's chain; may also change its tags,
      status, or extra fields.
  done ID [TEXT]     Mark the item finished.
  reopen ID [TEXT]   Move the item back to its initial status.
  rm ID              Delete the item.
  help               Show this help.

SCHEMA is a TOML file that describes the tracker:

  file = "items.toml"              tracker data file (project-local)
  name = "item"                    optional label used in output
  [status]
    initial = "open"               status of new items
    done    = "done"               status set by the `done` command
    reopen  = "open"               status set by the `reopen` command
    extra   = ["inprogress"]       other statuses allowed via `update -s`
  [tags]
    allowed = ["bug", "feature"]   optional; omit for any tag
  [fields]
    owner = "who is responsible"   optional extra per-item string fields

Items are called "items" and tracked by a sequential number.
The tracker file is plain TOML and can also be edited by hand.
Requires Python 3.11+ and the tomlkit package (pip install tomlkit).
"""

import contextlib
import os
import sys
import tempfile
import tomlkit
from datetime import datetime, timezone
from tomlkit.items import AoT, Whitespace

BUILTIN_KEYS = ("id", "title", "status", "created", "description", "tags", "events")


def die(msg):
    print(f"skbugs: {msg}", file=sys.stderr)
    sys.exit(1)


def now():
    return datetime.now(timezone.utc).isoformat(timespec="seconds")


def who():
    return os.environ.get("SKBUGS_USER") or os.environ.get("USER") or ""


# --- tomlkit-backed reading and writing ------------------------------------

def load_doc(path):
    if not os.path.exists(path):
        return None
    try:
        with open(path, encoding="utf-8") as f:
            return tomlkit.load(f)
    except tomlkit.exceptions.ParseError as e:
        die(f"{path}: bad TOML ({e})")


def fresh_doc():
    doc = tomlkit.document()
    doc.add(tomlkit.comment("skbugs tracker file. Hand edits, comments, and"))
    doc.add(tomlkit.comment("formatting are preserved; skbugs only rewrites"))
    doc.add(tomlkit.comment("the parts it changes."))
    return doc


def save_doc(path, doc):
    """Write the tracker atomically, in UTF-8, with LF endings.

    Three properties, each of which was missing and cost real data:

    - **Serialise before opening the target.** `open(path, "w")` truncates, so
      an error raised while writing leaves a 0-byte tracker. On Windows the
      locale codec is cp1252, so a single Persian or CJK character in an event
      raised UnicodeEncodeError *after* the file was already emptied: a 500 KB
      tracker destroyed by one message. Dumping to a string first means a
      failure cannot touch the file at all.
    - **Write to a sibling temp file and `os.replace`.** A crash, a full disk or
      a second process reading mid-write leaves the previous tracker intact
      rather than a half-written one.
    - **`encoding="utf-8"`, `newline="\\n"`.** The locale codec made non-ASCII
      text unrecordable, and text mode on Windows translated every LF to CRLF,
      which is not what the LF-only repos this tool runs in expect.
    """
    text = tomlkit.dumps(doc)
    directory = os.path.dirname(os.path.abspath(path))
    fd, tmp = tempfile.mkstemp(dir=directory, prefix=".skbugs-", suffix=".tmp")
    try:
        with os.fdopen(fd, "w", encoding="utf-8", newline="\n") as f:
            f.write(text)
        os.replace(tmp, path)
    except BaseException:
        with contextlib.suppress(OSError):
            os.remove(tmp)
        raise


def seal(t):
    # End a freshly built table with a newline so the next [[section]] gets
    # its usual blank line, matching the classic file layout.
    last = t.value.last_item()
    if last is not None:
        last.trivia.trail = "\n"


def build_event(ev):
    e = tomlkit.table()
    e["at"] = ev["at"]
    if ev.get("who"):
        e["who"] = ev["who"]
    if ev.get("status"):
        e["status"] = ev["status"]
    if ev.get("tags"):
        e["tags"] = tomlkit.array()
        for tag in ev["tags"]:
            e["tags"].append(tag)
    e["text"] = ev.get("text", "")
    seal(e)
    return e


def build_item(it):
    t = tomlkit.table()
    t["id"] = it["id"]
    t["title"] = it["title"]
    t["status"] = it["status"]
    t["created"] = it["created"]
    if it.get("description"):
        t["description"] = it["description"]
    if it.get("tags"):
        t["tags"] = tomlkit.array()
        for tag in it["tags"]:
            t["tags"].append(tag)
    for k, v in it.items():
        if k in BUILTIN_KEYS or not isinstance(v, str):
            continue
        t[k] = v
    if it.get("events"):
        t["events"] = tomlkit.aot()
        for ev in it["events"]:
            t["events"].append(build_event(ev))
    seal(t)
    return t


def append_item(doc, t):
    items = doc.get("items")
    if not isinstance(items, AoT):
        items = tomlkit.aot()
        doc["items"] = items
    t.trivia.indent = "\n"
    items.append(t)


def take_end_blank(container):
    # Pop and return a trailing Whitespace from a tomlkit container body.
    body = container._body
    if body and body[-1][0] is None and isinstance(body[-1][1], Whitespace):
        return body.pop()[1]
    return None


def append_event(it, ev):
    events = it.get("events")
    if not isinstance(events, AoT):
        events = tomlkit.aot()
        it["events"] = events
    # tomlkit stores a section's trailing blank line as a Whitespace inside
    # the innermost table that ends it. Move it to the end of the newly
    # appended event, so it keeps separating sections after the next append.
    blank = None
    if len(events):
        blank = take_end_blank(events[-1].value)
    else:
        body = it.value._body
        if (
            len(body) >= 2
            and body[-1][0] is not None
            and getattr(body[-1][0], "key", None) == "events"
            and body[-2][0] is None
            and isinstance(body[-2][1], Whitespace)
        ):
            blank = body.pop(-2)[1]
    if blank is None:
        blank = tomlkit.ws("\n")
    ev.trivia.indent = "\n"
    events.append(ev)
    ev.value._body.append((None, blank))


def load_items(path):
    doc = load_doc(path)
    if doc is None or "items" not in doc:
        return []
    return doc["items"]


def load_schema(path):
    if not os.path.exists(path):
        die(f"schema not found: {path}")
    try:
        with open(path, encoding="utf-8") as f:
            s = tomlkit.load(f).unwrap()
    except tomlkit.exceptions.ParseError as e:
        die(f"{path}: bad TOML ({e})")
    if not isinstance(s.get("file"), str) or not s["file"]:
        die(f"{path}: schema must set file = \"items.toml\"")
    st = s.get("status") or {}
    initial = st.get("initial", "open")
    done = st.get("done", "done")
    reopen = st.get("reopen", initial)
    valid = []
    for v in [initial, done, reopen] + list(st.get("extra") or []):
        if v not in valid:
            valid.append(v)
    for v in valid:
        if not isinstance(v, str) or not v:
            die(f"{path}: statuses must be non-empty strings")
    allowed = (s.get("tags") or {}).get("allowed") or []
    for t in allowed:
        if not isinstance(t, str):
            die(f"{path}: tags.allowed must be strings")
    fields = s.get("fields") or {}
    for k, v in fields.items():
        if k in BUILTIN_KEYS:
            die(f"{path}: field '{k}' clashes with a builtin item key")
        if not isinstance(v, str):
            die(f"{path}: field '{k}' must be a string (help text)")
    return {
        "file": s["file"],
        "name": s.get("name", "item"),
        "initial": initial,
        "done": done,
        "reopen": reopen,
        "valid": valid,
        "allowed": allowed,
        "fields": fields,
    }


def tracker(schema):
    return os.path.join(os.getcwd(), schema["file"])


# --- validation helpers ----------------------------------------------------

def check_tags(schema, tags):
    allowed = schema["allowed"]
    for t in tags:
        if allowed and t not in allowed:
            die(f"tag '{t}' not allowed (schema allows: {', '.join(allowed)})")


def check_status(schema, st):
    if st not in schema["valid"]:
        die(f"status '{st}' not in schema (valid: {', '.join(schema['valid'])})")


def check_fields(schema, fields):
    for k in fields:
        if k not in schema["fields"]:
            die(f"field '{k}' not in schema (valid: {', '.join(schema['fields']) or 'none'})")


# --- argument parsing ------------------------------------------------------

def flags(args):
    o = {"pos": [], "d": None, "t": None, "s": None, "f": []}
    i = 0
    while i < len(args):
        a = args[i]
        if a in ("-d", "-t", "-s"):
            if i + 1 >= len(args):
                die(f"flag {a} needs a value")
            i += 1
            o[a[1:]] = args[i]
        elif a == "-f":
            if i + 1 >= len(args):
                die("flag -f needs field=value")
            i += 1
            o["f"].append(args[i])
        elif a == "--":
            o["pos"].extend(args[i + 1:])
            break
        elif a.startswith("-") and a != "-":
            die(f"unknown flag: {a}")
        else:
            o["pos"].append(a)
        i += 1
    return o


def parse_tags(v):
    if v is None:
        return None
    out = []
    for t in v.split(","):
        t = t.strip()
        if t and t not in out:
            out.append(t)
    return out


def parse_fields(v):
    out = {}
    for item in v:
        if "=" not in item:
            die(f"field must be field=value, got '{item}'")
        k, val = item.split("=", 1)
        k = k.strip()
        if not k:
            die("empty field name")
        out[k] = val
    return out


def find_item(items, sid):
    try:
        n = int(sid)
    except ValueError:
        die(f"bad item id: {sid}")
    for it in items:
        if it["id"] == n:
            return it
    die(f"item {n}: not found")


# --- commands --------------------------------------------------------------

def cmd_new(schema, args):
    o = flags(args)
    if len(o["pos"]) != 1:
        die("usage: new TITLE [-d DESC] [-t tag,tag] [-f field=value]")
    if o["s"] is not None:
        die("new uses the schema's initial status; change it later with update -s")
    title = o["pos"][0]
    if not title.strip():
        die("empty title")
    tags = parse_tags(o["t"]) or []
    check_tags(schema, tags)
    fields = parse_fields(o["f"])
    check_fields(schema, fields)
    path = tracker(schema)
    doc = load_doc(path)
    if doc is None:
        doc = fresh_doc()
    items = doc.get("items") or []
    it = {
        "id": max((i["id"] for i in items), default=0) + 1,
        "title": title,
        "status": schema["initial"],
        "created": now(),
        "tags": tags,
        "events": [],
    }
    if o["d"]:
        it["description"] = o["d"]
    for k, v in fields.items():
        it[k] = v
    append_item(doc, build_item(it))
    save_doc(path, doc)
    print(f"{schema['name']} {it['id']} ({it['status']}): {title}")


def cmd_list(schema, args):
    o = flags(args)
    if o["pos"] or o["d"] or o["f"]:
        die("usage: list [-s STATUS] [-t tag,tag]")
    if o["s"] is not None:
        check_status(schema, o["s"])
    ttags = parse_tags(o["t"]) or []
    check_tags(schema, ttags)
    items = sorted(load_items(tracker(schema)), key=lambda i: i.get("id", 0))
    width = max(len(x) for x in schema["valid"])
    for it in items:
        if o["s"] is not None and it.get("status") != o["s"]:
            continue
        if ttags and not set(ttags) <= set(it.get("tags", [])):
            continue
        line = f"{it.get('id', '?'):>3}  {it.get('status', '?'):<{width}}  {it.get('title', '?')}"
        if it.get("tags"):
            line += f"  [{', '.join(it['tags'])}]"
        print(line)


def cmd_show(schema, args):
    o = flags(args)
    if len(o["pos"]) != 1:
        die("usage: show ID")
    it = find_item(load_items(tracker(schema)), o["pos"][0])

    def L(label, val):
        print(f"  {label:<12} {val}")

    print(f"{schema['name']} {it.get('id', '?')} ({it.get('status', '?')})")
    L("title", it.get("title", "?"))
    L("created", it.get("created", "?"))
    if it.get("tags"):
        L("tags", ", ".join(it["tags"]))
    if it.get("description"):
        L("description", it["description"])
    for k in schema["fields"]:
        if it.get(k):
            L(k, it[k])
    events = it.get("events", [])
    if not events:
        L("events", "(none yet)")
        return
    L("events", "")
    for ev in events:
        bits = [ev.get("at", "?")]
        if ev.get("who"):
            bits.append(ev["who"])
        if ev.get("status"):
            bits.append(f"-> {ev['status']}")
        if ev.get("tags"):
            bits.append(f"tags: {', '.join(ev['tags'])}")
        if ev.get("text"):
            bits.append(ev["text"])
        print("    " + "  ".join(bits))


def cmd_update(schema, args):
    o = flags(args)
    if len(o["pos"]) != 2:
        die("usage: update ID TEXT [-t tag,tag] [-s STATUS] [-f field=value]")
    path = tracker(schema)
    doc = load_doc(path)
    items = doc.get("items") if doc is not None else None
    it = find_item(items or [], o["pos"][0])
    ev = {"at": now(), "text": o["pos"][1]}
    if who():
        ev["who"] = who()
    if o["s"] is not None:
        check_status(schema, o["s"])
        it["status"] = o["s"]
        ev["status"] = o["s"]
    if o["t"] is not None:
        tags = parse_tags(o["t"]) or []
        check_tags(schema, tags)
        it["tags"] = tags
        ev["tags"] = tags
    if o["f"]:
        fields = parse_fields(o["f"])
        check_fields(schema, fields)
        for k, v in fields.items():
            it[k] = v
        ev["text"] += " (" + ", ".join(f"{k}={v}" for k, v in fields.items()) + ")"
    append_event(it, build_event(ev))
    save_doc(path, doc)
    print(f"{schema['name']} {it['id']}: updated ({it['status']})")


def set_status(schema, args, target):
    o = flags(args)
    if len(o["pos"]) not in (1, 2):
        die(f"usage: {target} ID [TEXT]")
    path = tracker(schema)
    doc = load_doc(path)
    items = doc.get("items") if doc is not None else None
    it = find_item(items or [], o["pos"][0])
    text = o["pos"][1] if len(o["pos"]) == 2 else ""
    it["status"] = schema[target]
    ev = {"at": now(), "status": schema[target], "text": text}
    if who():
        ev["who"] = who()
    append_event(it, build_event(ev))
    save_doc(path, doc)
    print(f"{schema['name']} {it['id']}: {schema[target]}")


def cmd_done(schema, args):
    set_status(schema, args, "done")


def cmd_reopen(schema, args):
    set_status(schema, args, "reopen")


def cmd_rm(schema, args):
    o = flags(args)
    if len(o["pos"]) != 1:
        die("usage: rm ID")
    path = tracker(schema)
    doc = load_doc(path)
    items = doc.get("items") if doc is not None else None
    it = find_item(items or [], o["pos"][0])
    items.remove(it)
    if len(items):
        # Removing the last section can leave its separator blank behind as
        # a trailing line at EOF; drop it so the file stays tidy.
        last = items[-1]
        take_end_blank(last.value)
        evs = last.get("events")
        if isinstance(evs, AoT) and len(evs):
            take_end_blank(evs[-1].value)
    else:
        # The tracker is now empty: drop the blank line that separated the
        # header from the (removed) items so a later `new` renders cleanly.
        body = doc._body
        for i in range(len(body) - 1):
            k = body[i + 1][0]
            if k is not None and getattr(k, "key", None) == "items":
                k0, v0 = body[i]
                if k0 is None and isinstance(v0, Whitespace):
                    body.pop(i)
                break
    save_doc(path, doc)
    print(f"{schema['name']} {it['id']}: removed")


# --- main ------------------------------------------------------------------

def main(argv):
    if not argv:
        print(__doc__, file=sys.stderr)
        return 1
    if argv[0] in ("-h", "--help"):
        print(__doc__)
        return 0
    schema = load_schema(argv[0])
    if len(argv) < 2:
        print(__doc__, file=sys.stderr)
        return 1
    cmd = argv[1]
    if cmd == "help":
        print(__doc__)
        return 0
    handlers = {
        "new": cmd_new,
        "list": cmd_list,
        "show": cmd_show,
        "update": cmd_update,
        "done": cmd_done,
        "reopen": cmd_reopen,
        "rm": cmd_rm,
    }
    handler = handlers.get(cmd)
    if handler is None:
        die(f"unknown command '{cmd}' (try: help)")
    handler(schema, argv[2:])
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
