use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    fs,
    io::{self, Write},
    path::Path,
};

use super::{Catalog, context_segment};

const USAGE: &str = "Usage: slimenrf-tools locales new <locale>\n\
       slimenrf-tools locales check [<locale>]\n\
       slimenrf-tools locales sync <locale>\n\n\
new and sync seed entries with English text marked # TRANSLATE.\n\
check validates keys and placeholders; review # TRANSLATE markers separately.";
const ENGLISH: &str = "en.yml";
const TRANSLATE: &str = " # TRANSLATE";

/// Create, check or synchronize YAML catalogs in the workspace's `locales` directory.
///
/// # Errors
/// Returns an error for invalid arguments, catalogs, or failed file operations.
pub fn run(args: &[OsString]) -> Result<(), String> {
    run_in(&crate::workspace_root().join("locales"), args)
}

fn run_in(directory: &Path, args: &[OsString]) -> Result<(), String> {
    let [command, arguments @ ..] = args else {
        return Err(USAGE.into());
    };
    if (command == "--help" || command == "-h") && arguments.is_empty() {
        println!("{USAGE}");
        return Ok(());
    }
    let (mode, locale) = match (command.to_str(), arguments) {
        (Some("check"), []) => ("check", None),
        (Some(mode @ ("new" | "check" | "sync")), [locale]) => {
            let code = locale
                .to_str()
                .filter(|code| valid_locale_code(code))
                .ok_or_else(|| {
                    format!("Expected a locale code such as fr or pt-BR, got {locale:?}")
                })?;
            (mode, Some(code))
        }
        _ => return Err(USAGE.into()),
    };
    if mode != "check" && locale.is_some_and(|code| code.eq_ignore_ascii_case("en")) {
        return Err(format!("{ENGLISH} is the source catalog; edit it directly"));
    }

    let (_, english) = read_catalog(&directory.join(ENGLISH))?;
    match (mode, locale) {
        ("new", Some(code)) => new_catalog(&directory.join(format!("{code}.yml")), &english),
        ("sync", Some(code)) => sync_catalog(&directory.join(format!("{code}.yml")), &english),
        ("check", code) => {
            match code {
                None => check_all(directory, &english)?,
                Some("en") => (),
                Some(code) => check_catalog(&directory.join(format!("{code}.yml")), &english)?,
            }
            println!("Catalog keys and placeholders match. Review # TRANSLATE markers separately.");
            Ok(())
        }
        _ => unreachable!("invalid command and locale combination after argument parsing"),
    }
}

fn valid_locale_code(code: &str) -> bool {
    let mut subtags = code.split('-');
    subtags.next().is_some_and(|language| {
        !language.is_empty() && language.bytes().all(|b| b.is_ascii_alphabetic())
    }) && subtags.all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric()))
}

fn read_catalog(path: &Path) -> Result<(String, Catalog), String> {
    let content =
        fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let catalog = Catalog::parse(&path.display().to_string(), &content)?;
    Ok((content, catalog))
}

fn check_all(directory: &Path, english: &Catalog) -> Result<(), String> {
    let entries =
        fs::read_dir(directory).map_err(|error| format!("{}: {error}", directory.display()))?;
    let mut paths: Vec<_> = entries
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<_>>()
        .map_err(|error| format!("{}: {error}", directory.display()))?;
    paths.sort_unstable();
    let mut issues = Vec::new();
    for path in paths {
        let name = path.file_name().and_then(|name| name.to_str());
        if name == Some(ENGLISH) {
            continue;
        }
        if !name.is_some_and(|name| name.strip_suffix(".yml").is_some_and(valid_locale_code)) {
            issues.push(format!("Expected a <locale>.yml file: {}", path.display()));
        } else if let Err(error) = check_catalog(&path, english) {
            issues.push(error);
        }
    }
    if issues.is_empty() {
        Ok(())
    } else {
        Err(issues.join("\n"))
    }
}

fn check_catalog(path: &Path, english: &Catalog) -> Result<(), String> {
    let (_, catalog) = read_catalog(path)?;
    let issues = english.issues(&catalog);
    if issues.is_empty() {
        Ok(())
    } else {
        Err(format!("{}:\n  {}", path.display(), issues.join("\n  ")))
    }
}

fn stage_catalog(path: &Path, data: &[u8]) -> io::Result<tempfile::NamedTempFile> {
    let directory = path.parent().unwrap_or_else(|| Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(data)?;
    Ok(file)
}

fn new_catalog(path: &Path, english: &Catalog) -> Result<(), String> {
    let mut data = Vec::new();
    data.extend_from_slice(
        b"# Translate the English text and remove each TRANSLATE marker after review.\n",
    );
    render_entries(
        &mut data,
        english
            .messages
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str())),
        0,
        "\n",
    )?;
    let result = parse_generated(path, &data)?;
    if result.messages != english.messages {
        return Err(format!(
            "{}: generated text does not match English",
            path.display()
        ));
    }
    stage_catalog(path, &data)
        .and_then(|file| file.persist_noclobber(path).map_err(|error| error.error))
        .map_err(|error| format!("Cannot create {}: {error}", path.display()))?;
    println!(
        "Created {}. Review entries marked # TRANSLATE.",
        path.display()
    );
    Ok(())
}

fn sync_catalog(path: &Path, english: &Catalog) -> Result<(), String> {
    let (content, locale) = read_catalog(path)?;
    let Some((data, count)) = append_missing(path, english, &locale, &content)? else {
        println!("{}: no missing keys", path.display());
        return Ok(());
    };
    stage_catalog(path, &data)
        .and_then(|file| {
            file.as_file()
                .set_permissions(fs::metadata(path)?.permissions())?;
            file.persist(path).map_err(|error| error.error)
        })
        .map_err(|error| format!("Cannot replace {}: {error}", path.display()))?;
    println!(
        "{}: added {count} missing keys marked # TRANSLATE",
        path.display()
    );
    Ok(())
}

fn parse_generated(path: &Path, data: &[u8]) -> Result<Catalog, String> {
    let contents = str::from_utf8(data).map_err(|error| error.to_string())?;
    Catalog::parse(&path.display().to_string(), contents)
}

fn key_text(segment: &str) -> &str {
    match segment {
        "true" => "\"true\"",
        "false" => "\"false\"",
        "null" => "\"null\"",
        _ => segment,
    }
}

fn render_entries<'a>(
    out: &mut Vec<u8>,
    entries: impl IntoIterator<Item = (&'a str, &'a str)>,
    indent: usize,
    newline: &str,
) -> Result<(), String> {
    let mut previous = Vec::new();
    for (key, value) in entries {
        let (section, leaf) = key.rsplit_once('.').unwrap_or(("", key));
        let mut depth = 0;
        for part in section.split('.').filter(|part| !part.is_empty()) {
            if previous.get(depth).copied() != Some(part) {
                previous.truncate(depth);
                previous.push(part);
                write!(
                    out,
                    "{:width$}{}:{newline}",
                    "",
                    key_text(part),
                    width = indent + 2 * depth
                )
                .expect("writing to a byte vector cannot fail");
            }
            depth += 1;
        }
        previous.truncate(depth);
        write!(
            out,
            "{:width$}{}: ",
            "",
            key_text(leaf),
            width = indent + 2 * depth
        )
        .expect("writing to a byte vector cannot fail");
        // JSON strings are double-quoted YAML scalars, preserving punctuation and line breaks.
        serde_json::to_writer(&mut *out, value).map_err(|error| error.to_string())?;
        out.extend_from_slice(TRANSLATE.as_bytes());
        out.extend_from_slice(newline.as_bytes());
    }
    Ok(())
}

struct Slot {
    offset: usize,
    indent: usize,
}

struct Section<'a> {
    key: &'a str,
    indent: usize,
    child_indent: Option<usize>,
}

impl<'a> Section<'a> {
    fn finish(self, offset: usize, comments: &[(usize, usize)]) -> Option<(&'a str, Slot)> {
        let indent = self.child_indent?;
        // Leave an outdented comment with the section that follows it.
        let offset = comments
            .iter()
            .find(|&&(indent, _)| indent <= self.indent)
            .map_or(offset, |&(_, offset)| offset);
        Some((self.key, Slot { offset, indent }))
    }
}

fn block_key(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.split_once(':')?;
    let key = key.trim_end();
    let key = key
        .strip_prefix('"')
        .and_then(|key| key.strip_suffix('"'))
        .or_else(|| {
            key.strip_prefix('\'')
                .and_then(|key| key.strip_suffix('\''))
        })
        .unwrap_or(key);
    if !context_segment(key) || value.starts_with(|c: char| !c.is_ascii_whitespace()) {
        return None;
    }
    Some((key, value.trim_start()))
}

fn block_slots<'a>(
    content: &str,
    locale: &Catalog,
    sections: &BTreeSet<&'a str>,
) -> BTreeMap<&'a str, Slot> {
    let mut slots = BTreeMap::new();
    let mut stack = vec![Section {
        key: "",
        indent: 0,
        child_indent: None,
    }];
    let mut key = String::new();
    let mut comments = Vec::new();
    let mut scalar_indent = None;
    let mut offset = 0;
    let mut end = content.len();
    for line in content.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let line = if start == 0 {
            line.strip_prefix('\u{feff}').unwrap_or(line)
        } else {
            line
        };
        let body = line.trim_start_matches(' ');
        let indent = line.len() - body.len();
        let body = body.trim_end();
        if body.is_empty() {
            continue;
        }
        if body.starts_with('#') {
            comments.push((indent, start));
            continue;
        }
        if indent == 0
            && (body == "..."
                || body
                    .strip_prefix("... ")
                    .is_some_and(|tail| tail.trim_start().starts_with('#')))
        {
            end = start;
            break;
        }
        if scalar_indent.is_some_and(|previous| indent > previous) {
            comments.clear();
            continue;
        }
        scalar_indent = None;
        let Some((segment, value)) = block_key(body) else {
            comments.clear();
            continue;
        };
        while stack.len() > 1 && stack.last().is_some_and(|section| indent <= section.indent) {
            let section = stack
                .pop()
                .expect("the stack contains the section being closed");
            slots.extend(section.finish(start, &comments));
        }
        comments.clear();
        let parent = stack
            .last_mut()
            .expect("the root mapping remains on the stack");
        if parent
            .child_indent
            .is_some_and(|expected| indent != expected)
        {
            continue;
        }
        key.clear();
        if !parent.key.is_empty() {
            key.push_str(parent.key);
            key.push('.');
        }
        key.push_str(segment);
        let section = sections.get(key.as_str()).copied();
        if section.is_none() && !locale.messages.contains_key(&key) {
            continue;
        }
        parent.child_indent = Some(indent);
        if let Some(key) = section.filter(|_| value.is_empty() || value.starts_with('#')) {
            stack.push(Section {
                key,
                indent,
                child_indent: None,
            });
        } else {
            scalar_indent = Some(indent);
        }
    }
    for section in stack {
        slots.extend(section.finish(end, &comments));
    }
    slots
}

fn append_missing(
    path: &Path,
    english: &Catalog,
    locale: &Catalog,
    content: &str,
) -> Result<Option<(Vec<u8>, usize)>, String> {
    let mut missing = english
        .messages
        .iter()
        .filter(|(key, _)| !locale.messages.contains_key(*key))
        .peekable();
    if missing.peek().is_none() {
        return Ok(None);
    }
    let sections: BTreeSet<_> = locale
        .messages
        .keys()
        .flat_map(|key| key.match_indices('.').map(|(index, _)| &key[..index]))
        .collect();
    let slots = block_slots(content, locale, &sections);
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    let mut added = 0;
    for (key, value) in missing {
        let mut prefix = key.as_str();
        while !prefix.is_empty() && !sections.contains(prefix) {
            prefix = prefix.rsplit_once('.').map_or("", |(parent, _)| parent);
            if locale.messages.contains_key(prefix) {
                return Err(format!(
                    "{}: cannot add {key}; {prefix} is already a translation",
                    path.display()
                ));
            }
        }
        if prefix == key.as_str() {
            return Err(format!(
                "{}: cannot add {key}; it is already a section",
                path.display()
            ));
        }
        let relative = if prefix.is_empty() {
            key.as_str()
        } else {
            &key[prefix.len() + 1..]
        };
        groups
            .entry(prefix)
            .or_default()
            .push((relative, value.as_str()));
        added += 1;
    }
    let mut edits = Vec::with_capacity(groups.len());
    for (group, entries) in groups {
        let slot = slots.get(group).ok_or_else(|| {
            let section = if group.is_empty() {
                "the catalog root"
            } else {
                group
            };
            format!(
                "{}: use a block mapping for {section} before syncing",
                path.display()
            )
        })?;
        edits.push((slot, entries));
    }
    edits.sort_unstable_by_key(|(slot, _)| (slot.offset, std::cmp::Reverse(slot.indent)));

    let newline = if content
        .split_once('\n')
        .is_some_and(|(first, _)| first.ends_with('\r'))
    {
        "\r\n"
    } else {
        "\n"
    };
    let mut output = Vec::with_capacity(content.len());
    let mut copied = 0;
    for (slot, entries) in edits {
        output.extend_from_slice(&content.as_bytes()[copied..slot.offset]);
        if !output.is_empty() && !output.ends_with(b"\n") {
            output.extend_from_slice(newline.as_bytes());
        }
        render_entries(&mut output, entries, slot.indent, newline)?;
        copied = slot.offset;
    }
    output.extend_from_slice(&content.as_bytes()[copied..]);

    // Do not write if an insertion was interpreted as part of a scalar or a different section.
    let result = parse_generated(path, &output)?;
    if result.messages.len() != locale.messages.len() + added
        || !locale
            .messages
            .iter()
            .all(|(key, value)| result.messages.get(key) == Some(value))
        || !english.messages.iter().all(|(key, value)| {
            locale.messages.contains_key(key) || result.messages.get(key) == Some(value)
        })
    {
        return Err(format!(
            "{}: cannot insert the missing keys without changing existing text",
            path.display()
        ));
    }
    Ok(Some((output, added)))
}

#[cfg(test)]
mod tests;
