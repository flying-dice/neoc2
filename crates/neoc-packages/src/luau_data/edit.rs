//! Changes to files of plain data. Each is laid out as what is around it, and keeps comments.

use std::ops::Range;

use super::{Entry, Field, Reader, Table, Value, is_name};

/// In bytes. A longer one is not taken over for new entries.
const LONGEST_INDENT: usize = 100;

/// Another text for one place in a file. Nothing changes before [`apply`].
pub struct Edit {
    place: Range<usize>,
    text: String,
}

/// The places must not overlap.
pub fn apply(file: &str, mut edits: Vec<Edit>) -> String {
    edits.sort_by_key(|edit| edit.place.start);
    let mut changed = String::with_capacity(file.len());
    let mut done = 0;
    for Edit { place, text } in edits {
        changed.push_str(&file[done..place.start]);
        changed.push_str(&text);
        done = place.end;
    }
    changed + &file[done..]
}

pub fn replace(value: &Value, text: String) -> Edit {
    Edit {
        place: value.place.clone(),
        text,
    }
}

/// Takes a field out of its table, with its line if nothing else is on that. Its comments stay.
pub fn remove(file: &str, field: &Field) -> Edit {
    let Entry {
        place, separator, ..
    } = &field.entry;
    let end = separator.map_or(place.end, |separator| separator + 1);
    let after = &file[end..];
    let text = comments_before(file, &field.entry, end);
    if !text.is_empty() {
        return Edit {
            place: place.start..end,
            text,
        };
    }
    let line_start = file[..place.start].trim_end_matches([' ', '\t']);
    let rest = after.trim_start_matches([' ', '\t']);
    // Not `line_end`, which looks at the whole file: this is called for each of many fields.
    let next_line = rest.strip_prefix("\r\n").or(rest.strip_prefix('\n'));
    let place = match next_line {
        Some(next_line) if line_start.ends_with('\n') => {
            line_start.len()..file.len() - next_line.len()
        }
        _ => place.start..file.len() - after.trim_start_matches(' ').len(),
    };
    Edit { place, text }
}

/// The comments of an entry that are before `end`, so that what is behind that can follow them.
fn comments_before(file: &str, entry: &Entry, end: usize) -> String {
    let mut kept = String::new();
    // Read again, because few entries of a file need theirs. It cannot fail where it has not before.
    let mut reader = Reader {
        keeps_comments: true,
        ..Reader::new(file, entry.place.start)
    };
    let _ = reader.entry(0);
    let comments = reader.comments.iter();
    for comment in comments.filter(|comment| comment.end <= end) {
        let ends_its_line = file[comment.end..].starts_with('\n');
        kept += &file[comment.clone()];
        kept += if ends_its_line { "\n" } else { " " };
    }
    // What is behind may begin with a new line or a space of its own.
    let after = &file[end..];
    let rest = after.trim_start_matches([' ', '\t']);
    let has_two_spaces = after.starts_with(' ') && kept.ends_with(' ');
    let ends_line_itself = rest.starts_with('\n') || rest.starts_with("\r\n");
    if has_two_spaces || ends_line_itself {
        kept.pop();
    }
    kept
}

/// Puts entries such as `pears = 1` at the end of a table, laid out as the others there.
pub fn insert(file: &str, table: &Table, entries: &[String]) -> Vec<Edit> {
    if entries.is_empty() {
        return Vec::new();
    }
    let mut edits = Vec::new();
    if let Some(Entry {
        place,
        separator: None,
        ..
    }) = &table.last_entry
    {
        edits.push(Edit {
            place: place.end..place.end,
            text: ",".to_owned(),
        });
    }
    let before = &file[..table.end];
    let last_line = &before[before.rfind('\n').map_or(0, |at| at + 1)..];
    let indent = &last_line[..last_line.len() - last_line.trim_start().len()];
    let before_space = before.trim_end().len();
    edits.push(if last_line == indent {
        Edit {
            place: table.end - indent.len()..table.end,
            text: lines(file, table, indent, entries),
        }
    } else if table.last_entry.is_some() {
        Edit {
            place: before_space..table.end,
            text: format!(" {} ", entries.join(", ")),
        }
    } else {
        // An empty table on one line gets lines of its own.
        Edit {
            place: before_space..table.end,
            text: line_end(file).to_owned() + &lines(file, table, indent, entries),
        }
    });
    edits
}

/// A line for each entry, and `indent` for the end of the table.
fn lines(file: &str, table: &Table, indent: &str, entries: &[String]) -> String {
    let last_entry = table.last_entry.as_ref();
    let indent_of_last = last_entry.and_then(|last| indent_before(file, last.place.start));
    // It is there once for each entry, so one that nobody would write could fill the memory.
    let is_usual = |indent: &&str| indent.len() <= LONGEST_INDENT;
    let indent_of_entry = indent_of_last.filter(is_usual).map_or_else(
        || format!("{}\t", Some(indent).filter(is_usual).unwrap_or_default()),
        str::to_owned,
    );
    let line_end = line_end(file);
    let lines = entries.iter();
    let lines = lines.map(|entry| format!("{indent_of_entry}{entry},{line_end}"));
    lines.chain([indent.to_owned()]).collect()
}

fn line_end(file: &str) -> &'static str {
    if file.contains("\r\n") { "\r\n" } else { "\n" }
}

/// What is before this place in its line, if that is only space.
fn indent_before(file: &str, place: usize) -> Option<&str> {
    let before = &file[..place];
    let line = &before[before.rfind('\n')? + 1..];
    line.trim_start().is_empty().then_some(line)
}

/// How a table names a field.
pub fn key(name: &str) -> String {
    if is_name(name) {
        name.to_owned()
    } else {
        format!("[\"{name}\"]")
    }
}

#[cfg(test)]
mod tests {
    use super::{super::parse, *};

    #[test]
    fn a_field_goes_with_its_line() {
        for (before, after) in [
            ("return { a = 1, b = 2 }", "return { b = 2 }"),
            ("return { b = 2, a = 1 }", "return { b = 2, }"),
            ("return {\n\ta = 1,\n\tb = 2,\n}", "return {\n\tb = 2,\n}"),
            (
                "return {\r\n\ta = 1,\r\n\tb = 2,\r\n}",
                "return {\r\n\tb = 2,\r\n}",
            ),
            ("return {\n\ta = 1, -- one\n}", "return {\n\t-- one\n}"),
            (
                "return { a = 1 --[[one]], b = 2 }",
                "return { --[[one]] b = 2 }",
            ),
            (
                "return { a = 1 -- one\n, b = 2 }",
                "return { -- one\n b = 2 }",
            ),
            (
                "return {\n\ta = -- one\n\t\t1, --[[two]]\n\tb = 2,\n}",
                "return {\n\t-- one\n --[[two]]\n\tb = 2,\n}",
            ),
        ] {
            let table = parse(before).unwrap();
            let field = table.fields.iter().find(|field| field.name == "a");
            let edit = remove(before, field.unwrap());
            assert_eq!(apply(before, vec![edit]), after);
            parse(after).unwrap();
        }
    }

    #[test]
    fn a_very_long_indentation_is_not_repeated() {
        let indent = " ".repeat(1000);
        for before in [
            format!("return {{\n{indent}b = 2,\n}}"),
            format!("return {{\n{indent}}}"),
        ] {
            let table = parse(&before).unwrap();
            let after = apply(&before, insert(&before, &table, &["a = 1".to_owned()]));
            assert!(after.contains("\n\ta = 1,\n"), "{after}");
        }
    }

    #[test]
    fn a_new_entry_looks_like_the_others() {
        for (before, after) in [
            ("return {}", "return {\n\ta = 1,\n}"),
            ("return { b = 2 }", "return { b = 2, a = 1 }"),
            ("return { b = 2, }", "return { b = 2, a = 1 }"),
            (
                "return {\n\tb = 2 -- two\n}\n",
                "return {\n\tb = 2, -- two\n\ta = 1,\n}\n",
            ),
            (
                "return {\n\tb = 2,\n\t-- end\n}\n",
                "return {\n\tb = 2,\n\t-- end\n\ta = 1,\n}\n",
            ),
            ("return {\n}", "return {\n\ta = 1,\n}"),
            ("return {\n  b = 2\n}", "return {\n  b = 2,\n  a = 1,\n}"),
            (
                "return {\r\n\tb = 2,\r\n}",
                "return {\r\n\tb = 2,\r\n\ta = 1,\r\n}",
            ),
        ] {
            let table = parse(before).unwrap();
            let edits = insert(before, &table, &["a = 1".to_owned()]);
            assert_eq!(apply(before, edits), after);
            parse(after).unwrap();
        }
        let table = parse("return {}").unwrap();
        let entries = ["a = 1", "b = 2"].map(str::to_owned);
        assert_eq!(
            apply("return {}", insert("return {}", &table, &entries)),
            "return {\n\ta = 1,\n\tb = 2,\n}"
        );
    }
}
