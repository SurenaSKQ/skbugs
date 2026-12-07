// SPDX-License-Identifier:0BSD
// Copyright (C) 2026 by Surena Karimpour Ghannadi suren.karimp@gmail.com

use std::collections::HashSet;
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use tempfile::NamedTempFile;
use toml_edit::{Array, ArrayOfTables, DocumentMut, Item, Table, Value, value};

const BUILTIN_KEYS: &[&str] = &[
    "id",
    "title",
    "status",
    "created",
    "description",
    "tags",
    "events",
];

const HELP: &str = r#"skbugs: tiny schema-driven item tracker.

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
    done    = "done"               status set by `done`
    reopen  = "open"               status set by `reopen`
    extra   = ["inprogress"]       other statuses allowed via `update -s`
  [tags]
    allowed = ["bug", "feature"]   optional; omit for any tag
  [fields]
    owner = "who is responsible"   optional extra per-item string field

Items are called "items" and tracked by a sequential number.
The tracker file is plain TOML and can also be edited by hand.
"#;

#[derive(Debug)]
struct SkbugsError(String);

type Result<T> = std::result::Result<T, SkbugsError>;

impl From<String> for SkbugsError {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for SkbugsError {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

#[derive(Debug)]
struct Schema {
    tracker_file: String,
    name: String,
    initial: String,
    done: String,
    reopen: String,
    valid_statuses: Vec<String>,
    allowed_tags: Vec<String>,
    fields: Vec<(String, String)>,
}

#[derive(Default)]
struct Options {
    positional: Vec<String>,
    description: Option<String>,
    tags: Option<String>,
    status: Option<String>,
    fields: Vec<String>,
}

fn read_document(path: &Path) -> Result<Option<DocumentMut>> {
    if !path.exists() {
        return Ok(None);
    }
    let text = fs::read_to_string(path)
        .map_err(|err| SkbugsError(format!("{}: {err}", path.display())))?;
    text.parse::<DocumentMut>()
        .map(Some)
        .map_err(|err| SkbugsError(format!("{}: bad TOML ({err})", path.display())))
}

fn string_or<'a>(item: Option<&'a Item>, default: &'a str) -> Result<String> {
    match item {
        None => Ok(default.to_owned()),
        Some(value) => value
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| "expected a string".into()),
    }
}

fn string_array(item: Option<&Item>, context: &str) -> Result<Vec<String>> {
    let Some(item) = item else {
        return Ok(Vec::new());
    };
    let Some(array) = item.as_array() else {
        return Err(format!("{context} must be an array of strings").into());
    };
    array
        .iter()
        .map(|value| {
            value
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("{context} must contain only strings").into())
        })
        .collect()
}

fn load_schema(path: &Path) -> Result<Schema> {
    if !path.exists() {
        return Err(format!("schema not found: {}", path.display()).into());
    }
    let mut doc = read_document(path)?
        .ok_or_else(|| SkbugsError(format!("schema not found: {}", path.display())))?;
    let file = doc
        .get("file")
        .and_then(Item::as_str)
        .filter(|file| !file.is_empty())
        .ok_or_else(|| {
            SkbugsError(format!(
                "{}: schema must set file = \"items.toml\"",
                path.display()
            ))
        })?
        .to_owned();

    let status = doc.get_mut("status").and_then(Item::as_table_mut);
    let initial = string_or(status.as_ref().and_then(|t| t.get("initial")), "open")?;
    let done = string_or(status.as_ref().and_then(|t| t.get("done")), "done")?;
    let reopen = string_or(status.as_ref().and_then(|t| t.get("reopen")), &initial)?;
    let extras = string_array(status.as_ref().and_then(|t| t.get("extra")), "status.extra")?;

    let mut valid_statuses = Vec::new();
    for candidate in [&initial, &done, &reopen].into_iter().chain(extras.iter()) {
        if candidate.is_empty() {
            return Err(format!("{}: statuses must be non-empty strings", path.display()).into());
        }
        if !valid_statuses.contains(candidate) {
            valid_statuses.push(candidate.clone());
        }
    }

    let tags = doc.get("tags").and_then(Item::as_table);
    let allowed_tags = string_array(tags.and_then(|t| t.get("allowed")), "tags.allowed")?;

    let fields_table = doc.get("fields").and_then(Item::as_table);
    let mut fields = Vec::new();
    if let Some(table) = fields_table {
        for (key, value) in table.iter() {
            if BUILTIN_KEYS.contains(&key) {
                return Err(format!(
                    "{}: field '{}' clashes with a builtin item key",
                    path.display(),
                    key
                )
                .into());
            }
            let help = value.as_str().ok_or_else(|| {
                SkbugsError(format!(
                    "{}: field '{}' must be a string (help text)",
                    path.display(),
                    key
                ))
            })?;
            fields.push((key.to_owned(), help.to_owned()));
        }
    }

    let name = string_or(doc.get("name"), "item")?;
    Ok(Schema {
        tracker_file: file,
        name,
        initial,
        done,
        reopen,
        valid_statuses,
        allowed_tags,
        fields,
    })
}

fn tracker_path(schema: &Schema) -> PathBuf {
    env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(&schema.tracker_file)
}

fn parse_options(args: &[String]) -> Result<Options> {
    let mut parsed = Options::default();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        match arg.as_str() {
            "-d" | "-t" | "-s" => {
                if i + 1 >= args.len() {
                    return Err(format!("flag {arg} needs a value").into());
                }
                i += 1;
                let value = args[i].clone();
                match arg.as_str() {
                    "-d" => parsed.description = Some(value),
                    "-t" => parsed.tags = Some(value),
                    "-s" => parsed.status = Some(value),
                    _ => unreachable!(),
                }
            }
            "-f" => {
                if i + 1 >= args.len() {
                    return Err("flag -f needs field=value".into());
                }
                i += 1;
                parsed.fields.push(args[i].clone());
            }
            "--" => {
                parsed.positional.extend(args[i + 1..].iter().cloned());
                break;
            }
            _ if arg.starts_with('-') && arg != "-" => {
                return Err(format!("unknown flag: {arg}").into());
            }
            _ => parsed.positional.push(arg.clone()),
        }
        i += 1;
    }
    Ok(parsed)
}

fn parse_tags(value: Option<&str>) -> Option<Vec<String>> {
    value.map(|value| {
        let mut seen = HashSet::new();
        value
            .split(',')
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .filter(|tag| seen.insert((*tag).to_owned()))
            .map(str::to_owned)
            .collect()
    })
}

fn parse_fields(values: &[String]) -> Result<Vec<(String, String)>> {
    let mut fields: Vec<(String, String)> = Vec::new();
    for item in values {
        let Some((key, value)) = item.split_once('=') else {
            return Err(format!("field must be field=value, got '{item}'").into());
        };
        let key = key.trim();
        if key.is_empty() {
            return Err("empty field name".into());
        }
        if let Some((_, existing)) = fields.iter_mut().find(|(name, _)| name == key) {
            *existing = value.to_owned();
        } else {
            fields.push((key.to_owned(), value.to_owned()));
        }
    }
    Ok(fields)
}

fn check_tags(schema: &Schema, tags: &[String]) -> Result<()> {
    for tag in tags {
        if !schema.allowed_tags.is_empty() && !schema.allowed_tags.contains(tag) {
            return Err(format!(
                "tag '{tag}' not allowed (schema allows: {})",
                schema.allowed_tags.join(", ")
            )
            .into());
        }
    }
    Ok(())
}

fn check_status(schema: &Schema, status: &str) -> Result<()> {
    if !schema.valid_statuses.iter().any(|valid| valid == status) {
        return Err(format!(
            "status '{status}' not in schema (valid: {})",
            schema.valid_statuses.join(", ")
        )
        .into());
    }
    Ok(())
}

fn check_fields(schema: &Schema, fields: &[(String, String)]) -> Result<()> {
    for (key, _) in fields {
        if !schema.fields.iter().any(|(allowed, _)| allowed == key) {
            let allowed = if schema.fields.is_empty() {
                "none".to_owned()
            } else {
                schema
                    .fields
                    .iter()
                    .map(|(key, _)| key.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            return Err(format!("field '{key}' not in schema (valid: {allowed})").into());
        }
    }
    Ok(())
}

fn utc_now() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let days = seconds.div_euclid(86_400);
    let day_seconds = seconds.rem_euclid(86_400);

    // Civil date conversion from days since 1970-01-01, entirely in std.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    let hour = day_seconds / 3_600;
    let minute = (day_seconds % 3_600) / 60;
    let second = day_seconds % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}+00:00")
}

fn author() -> Option<String> {
    env::var("SKBUGS_USER")
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| env::var("USER").ok().filter(|value| !value.is_empty()))
}

fn string_array_value(values: &[String]) -> Item {
    let mut array = Array::new();
    for item in values {
        array.push(item.as_str());
    }
    Item::Value(Value::Array(array))
}

fn build_event(
    at: &str,
    who: Option<&str>,
    status: Option<&str>,
    tags: Option<&[String]>,
    text: &str,
) -> Table {
    let mut event = Table::new();
    event["at"] = value(at);
    if let Some(who) = who.filter(|who| !who.is_empty()) {
        event["who"] = value(who);
    }
    if let Some(status) = status.filter(|status| !status.is_empty()) {
        event["status"] = value(status);
    }
    if let Some(tags) = tags.filter(|tags| !tags.is_empty()) {
        event["tags"] = string_array_value(tags);
    }
    event["text"] = value(text);
    event
}

fn build_item(
    id: i64,
    title: &str,
    status: &str,
    created: &str,
    description: Option<&str>,
    tags: &[String],
    fields: &[(String, String)],
) -> Table {
    let mut item = Table::new();
    item["id"] = value(id);
    item["title"] = value(title);
    item["status"] = value(status);
    item["created"] = value(created);
    if let Some(description) = description.filter(|value| !value.is_empty()) {
        item["description"] = value(description);
    }
    if !tags.is_empty() {
        item["tags"] = string_array_value(tags);
    }
    for (key, field_value) in fields {
        if !BUILTIN_KEYS.contains(&key.as_str()) {
            item[key] = value(field_value.as_str());
        }
    }
    item
}

fn items_from_doc(doc: Option<&DocumentMut>) -> Result<Vec<&Table>> {
    let Some(doc) = doc else {
        return Ok(Vec::new());
    };
    let Some(items) = doc.get("items") else {
        return Ok(Vec::new());
    };
    let Some(items) = items.as_array_of_tables() else {
        return Err("tracker 'items' must be an array of tables".into());
    };
    Ok(items.iter().collect())
}

fn item_id(item: &Table) -> Option<i64> {
    item.get("id").and_then(Item::as_integer)
}

fn find_item_index(items: &ArrayOfTables, id_text: &str) -> Result<usize> {
    let id = id_text
        .parse::<i64>()
        .map_err(|_| SkbugsError(format!("bad item id: {id_text}")))?;
    items
        .iter()
        .position(|item| item_id(item) == Some(id))
        .ok_or_else(|| format!("item {id}: not found").into())
}

fn get_items_mut(doc: &mut DocumentMut) -> Result<&mut ArrayOfTables> {
    if doc.get("items").is_none() {
        doc["items"] = Item::ArrayOfTables(ArrayOfTables::new());
    }
    doc.get_mut("items")
        .and_then(Item::as_array_of_tables_mut)
        .ok_or_else(|| "tracker 'items' must be an array of tables".into())
}

fn save_doc(path: &Path, doc: &DocumentMut) -> Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let text = doc.to_string();
    let mut temp = NamedTempFile::new_in(parent)
        .map_err(|err| SkbugsError(format!("{}: {err}", path.display())))?;
    temp.write_all(text.as_bytes())
        .and_then(|()| temp.as_file().sync_all())
        .map_err(|err| SkbugsError(format!("{}: {err}", path.display())))?;
    temp.persist(path)
        .map_err(|err| SkbugsError(format!("{}: {err}", path.display())))?;
    Ok(())
}

fn command_new(schema: &Schema, args: &[String]) -> Result<()> {
    let options = parse_options(args)?;
    if options.positional.len() != 1 {
        return Err("usage: new TITLE [-d DESC] [-t tag,tag] [-f field=value]".into());
    }
    if options.status.is_some() {
        return Err("new uses the schema's initial status; change it later with update -s".into());
    }
    let title = &options.positional[0];
    if title.trim().is_empty() {
        return Err("empty title".into());
    }
    let tags = parse_tags(options.tags.as_deref()).unwrap_or_default();
    check_tags(schema, &tags)?;
    let fields = parse_fields(&options.fields)?;
    check_fields(schema, &fields)?;

    let path = tracker_path(schema);
    let mut doc = read_document(&path)?.unwrap_or_else(|| {
        let mut doc = DocumentMut::new();
        doc.decor_mut().set_prefix(
            "# skbugs tracker file. Hand edits, comments, and\n# formatting are preserved; skbugs only rewrites\n# the parts it changes.\n",
        );
        doc
    });
    let current_items = items_from_doc(Some(&doc))?;
    let id = current_items
        .iter()
        .filter_map(|item| item_id(item))
        .max()
        .unwrap_or(0)
        + 1;
    let created = utc_now();
    let mut item = build_item(
        id,
        title,
        &schema.initial,
        &created,
        options.description.as_deref(),
        &tags,
        &fields,
    );
    let no_existing_items = doc
        .get("items")
        .and_then(Item::as_array_of_tables)
        .is_none_or(ArrayOfTables::is_empty);
    if no_existing_items {
        let trailing = doc.trailing().as_str().unwrap_or("").to_owned();
        if !trailing.is_empty() {
            item.decor_mut().set_prefix(trailing);
            doc.set_trailing("");
        }
    }
    get_items_mut(&mut doc)?.push(item);
    save_doc(&path, &doc)?;
    println!("{} {} ({}): {}", schema.name, id, schema.initial, title);
    Ok(())
}

fn command_list(schema: &Schema, args: &[String]) -> Result<()> {
    let options = parse_options(args)?;
    if !options.positional.is_empty() || options.description.is_some() || !options.fields.is_empty()
    {
        return Err("usage: list [-s STATUS] [-t tag,tag]".into());
    }
    if let Some(status) = options.status.as_deref() {
        check_status(schema, status)?;
    }
    let filter_tags = parse_tags(options.tags.as_deref()).unwrap_or_default();
    check_tags(schema, &filter_tags)?;
    let path = tracker_path(schema);
    let doc = read_document(&path)?;
    let mut items = items_from_doc(doc.as_ref())?;
    items.sort_by_key(|item| item_id(item).unwrap_or(0));
    let width = schema
        .valid_statuses
        .iter()
        .map(|status| status.chars().count())
        .max()
        .unwrap_or(0);
    for item in items {
        if options
            .status
            .as_deref()
            .is_some_and(|status| item.get("status").and_then(Item::as_str) != Some(status))
        {
            continue;
        }
        let item_tags = item
            .get("tags")
            .and_then(Item::as_array)
            .map(|tags| tags.iter().filter_map(Value::as_str).collect::<Vec<_>>())
            .unwrap_or_default();
        if !filter_tags
            .iter()
            .all(|tag| item_tags.contains(&tag.as_str()))
        {
            continue;
        }
        let id = item
            .get("id")
            .and_then(Item::as_integer)
            .map(|id| id.to_string())
            .unwrap_or_else(|| "?".to_owned());
        let status = item.get("status").and_then(Item::as_str).unwrap_or("?");
        let title = item.get("title").and_then(Item::as_str).unwrap_or("?");
        let mut line = format!("{id:>3}  {status:<width$}  {title}");
        if !item_tags.is_empty() {
            line.push_str(&format!("  [{}]", item_tags.join(", ")));
        }
        println!("{line}");
    }
    Ok(())
}

fn command_show(schema: &Schema, args: &[String]) -> Result<()> {
    let options = parse_options(args)?;
    if options.positional.len() != 1 {
        return Err("usage: show ID".into());
    }
    let path = tracker_path(schema);
    let doc = read_document(&path)?;
    let items = items_from_doc(doc.as_ref())?;
    let id = options.positional[0]
        .parse::<i64>()
        .map_err(|_| SkbugsError(format!("bad item id: {}", options.positional[0])))?;
    let item = items
        .into_iter()
        .find(|item| item_id(item) == Some(id))
        .ok_or_else(|| SkbugsError(format!("item {id}: not found")))?;

    let item_id_text = item_id(item)
        .map(|id| id.to_string())
        .unwrap_or_else(|| "?".to_owned());
    let status = item.get("status").and_then(Item::as_str).unwrap_or("?");
    println!("{} {} ({status})", schema.name, item_id_text);
    print_label(
        "title",
        item.get("title").and_then(Item::as_str).unwrap_or("?"),
    );
    print_label(
        "created",
        item.get("created").and_then(Item::as_str).unwrap_or("?"),
    );
    if let Some(tags) = item.get("tags").and_then(Item::as_array) {
        let tags = tags.iter().filter_map(Value::as_str).collect::<Vec<_>>();
        if !tags.is_empty() {
            print_label("tags", &tags.join(", "));
        }
    }
    if let Some(description) = item
        .get("description")
        .and_then(Item::as_str)
        .filter(|value| !value.is_empty())
    {
        print_label("description", description);
    }
    for (key, _) in &schema.fields {
        if let Some(field_value) = item
            .get(key)
            .and_then(Item::as_str)
            .filter(|s| !s.is_empty())
        {
            print_label(key, field_value);
        }
    }
    let events = item.get("events").and_then(Item::as_array_of_tables);
    let Some(events) = events.filter(|events| !events.is_empty()) else {
        print_label("events", "(none yet)");
        return Ok(());
    };
    print_label("events", "");
    for event in events.iter() {
        let mut parts = vec![
            event
                .get("at")
                .and_then(Item::as_str)
                .unwrap_or("?")
                .to_owned(),
        ];
        if let Some(who) = event
            .get("who")
            .and_then(Item::as_str)
            .filter(|s| !s.is_empty())
        {
            parts.push(who.to_owned());
        }
        if let Some(status) = event
            .get("status")
            .and_then(Item::as_str)
            .filter(|s| !s.is_empty())
        {
            parts.push(format!("-> {status}"));
        }
        if let Some(tags) = event.get("tags").and_then(Item::as_array) {
            let tags = tags.iter().filter_map(Value::as_str).collect::<Vec<_>>();
            if !tags.is_empty() {
                parts.push(format!("tags: {}", tags.join(", ")));
            }
        }
        if let Some(text) = event
            .get("text")
            .and_then(Item::as_str)
            .filter(|s| !s.is_empty())
        {
            parts.push(text.to_owned());
        }
        println!("    {}", parts.join("  "));
    }
    Ok(())
}

fn print_label(label: &str, text: &str) {
    println!("  {label:<12} {text}");
}

fn append_event(item: &mut Table, event: Table) {
    if item
        .get("events")
        .and_then(Item::as_array_of_tables)
        .is_none()
    {
        item["events"] = Item::ArrayOfTables(ArrayOfTables::new());
    }
    item["events"]
        .as_array_of_tables_mut()
        .expect("events was initialized as an array of tables")
        .push(event);
}

fn command_update(schema: &Schema, args: &[String]) -> Result<()> {
    let options = parse_options(args)?;
    if options.positional.len() != 2 {
        return Err("usage: update ID TEXT [-t tag,tag] [-s STATUS] [-f field=value]".into());
    }
    let path = tracker_path(schema);
    let mut doc = read_document(&path)?.unwrap_or_else(DocumentMut::new);
    let (index, status, event_status, tags, fields) = {
        let items = get_items_mut(&mut doc)?;
        let index = find_item_index(items, &options.positional[0])?;
        let item = items.get_mut(index).expect("located item exists");
        let mut status = item
            .get("status")
            .and_then(Item::as_str)
            .unwrap_or("?")
            .to_owned();
        let mut event_status = None;
        if let Some(new_status) = options.status.as_deref() {
            check_status(schema, new_status)?;
            item["status"] = value(new_status);
            status = new_status.to_owned();
            event_status = Some(new_status.to_owned());
        }
        let tags = if let Some(tags_value) = options.tags.as_deref() {
            let tags = parse_tags(Some(tags_value)).unwrap_or_default();
            check_tags(schema, &tags)?;
            item["tags"] = string_array_value(&tags);
            Some(tags)
        } else {
            None
        };
        let fields = if options.fields.is_empty() {
            Vec::new()
        } else {
            let fields = parse_fields(&options.fields)?;
            check_fields(schema, &fields)?;
            for (key, field_value) in &fields {
                item[key] = value(field_value.as_str());
            }
            fields
        };
        (index, status, event_status, tags, fields)
    };
    let mut text = options.positional[1].clone();
    if !fields.is_empty() {
        let changed = fields
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect::<Vec<_>>()
            .join(", ");
        text.push_str(&format!(" ({changed})"));
    }
    let author = author();
    let event = build_event(
        &utc_now(),
        author.as_deref(),
        event_status.as_deref(),
        tags.as_deref(),
        &text,
    );
    let items = get_items_mut(&mut doc)?;
    append_event(items.get_mut(index).expect("located item exists"), event);
    save_doc(&path, &doc)?;
    let id = options.positional[0].parse::<i64>().unwrap_or_default();
    println!("{} {id}: updated ({status})", schema.name);
    Ok(())
}

fn command_set_status(schema: &Schema, args: &[String], status: &str) -> Result<()> {
    let options = parse_options(args)?;
    if !(1..=2).contains(&options.positional.len()) {
        return Err(format!("usage: {status} ID [TEXT]").into());
    }
    let path = tracker_path(schema);
    let mut doc = read_document(&path)?.unwrap_or_else(DocumentMut::new);
    let (index, id) = {
        let items = get_items_mut(&mut doc)?;
        let index = find_item_index(items, &options.positional[0])?;
        let item = items.get_mut(index).expect("located item exists");
        item["status"] = value(status);
        (index, item_id(item).unwrap_or_default())
    };
    let text = options.positional.get(1).map(String::as_str).unwrap_or("");
    let author = author();
    let event = build_event(&utc_now(), author.as_deref(), Some(status), None, text);
    let items = get_items_mut(&mut doc)?;
    append_event(items.get_mut(index).expect("located item exists"), event);
    save_doc(&path, &doc)?;
    println!("{} {id}: {status}", schema.name);
    Ok(())
}

fn command_rm(schema: &Schema, args: &[String]) -> Result<()> {
    let options = parse_options(args)?;
    if options.positional.len() != 1 {
        return Err("usage: rm ID".into());
    }
    let path = tracker_path(schema);
    let mut doc = read_document(&path)?.unwrap_or_else(DocumentMut::new);
    let remove_last = doc
        .get("items")
        .and_then(Item::as_array_of_tables)
        .is_some_and(|items| items.len() == 1);
    let preserved_prefix = if remove_last {
        doc.get("items")
            .and_then(Item::as_array_of_tables)
            .and_then(|items| items.get(0))
            .and_then(|table| table.decor().prefix())
            .and_then(|prefix| prefix.as_str())
            .unwrap_or("")
            .to_owned()
    } else {
        String::new()
    };
    let trailing = if remove_last {
        doc.trailing().as_str().unwrap_or("").to_owned()
    } else {
        String::new()
    };
    let items = get_items_mut(&mut doc)?;
    let index = find_item_index(items, &options.positional[0])?;
    let item = items.remove(index);
    let id = item_id(&item).unwrap_or_default();
    if remove_last {
        doc.set_trailing(format!("{preserved_prefix}{trailing}"));
    }
    save_doc(&path, &doc)?;
    println!("{} {id}: removed", schema.name);
    Ok(())
}

fn run(args: &[String]) -> Result<i32> {
    if args.is_empty() {
        eprint!("{HELP}");
        return Ok(1);
    }
    if args[0] == "-h" || args[0] == "--help" {
        print!("{HELP}");
        return Ok(0);
    }
    let schema = load_schema(Path::new(&args[0]))?;
    if args.len() < 2 {
        eprint!("{HELP}");
        return Ok(1);
    }
    let command = &args[1];
    let command_args = &args[2..];
    match command.as_str() {
        "help" => {
            print!("{HELP}");
            Ok(0)
        }
        "new" => command_new(&schema, command_args).map(|()| 0),
        "list" => command_list(&schema, command_args).map(|()| 0),
        "show" => command_show(&schema, command_args).map(|()| 0),
        "update" => command_update(&schema, command_args).map(|()| 0),
        "done" => command_set_status(&schema, command_args, &schema.done).map(|()| 0),
        "reopen" => command_set_status(&schema, command_args, &schema.reopen).map(|()| 0),
        "rm" => command_rm(&schema, command_args).map(|()| 0),
        _ => Err(format!("unknown command '{command}' (try: help)").into()),
    }
}

fn main() -> ExitCode {
    let args = env::args().skip(1).collect::<Vec<_>>();
    match run(&args) {
        Ok(code) => ExitCode::from(code as u8),
        Err(error) => {
            eprintln!("skbugs: {}", error.0);
            ExitCode::FAILURE
        }
    }
}
