//! Changes single values in the text of a JSON file and leaves every other
//! byte alone. Parsing the file into `serde_json::Value` and writing it back
//! would sort the user's keys and round long numbers.
//!
//! Every function takes text that `serde_json` has accepted, so the scanner
//! only has to find where things are, not check them.

use std::ops::Range;

use serde_json::Value;

/// A key of an object and where its text and its value are.
struct Member {
    name: String,
    key: Range<usize>,
    value: Range<usize>,
}

/// Where the value of `path` (keys from the outermost object) is in `text`.
/// Of a repeated key the last one counts, as for `serde_json`.
pub fn find(text: &str, path: &[&str]) -> Option<Range<usize>> {
    let start = skip_space(text, 0);
    let mut range = start..value_end(text, start);
    for key in path {
        range = members(text, range.start)
            .into_iter()
            .rfind(|member| member.name == *key)?
            .value;
    }
    Some(range)
}

/// Sets `key` in the object at `path` to `value`. Returns `None` if there is
/// no object at `path`.
pub fn set(text: &str, path: &[&str], key: &str, value: &Value) -> Option<String> {
    let object = find(text, path)?;
    if !text[object.clone()].starts_with('{') {
        return None;
    }
    let members = members(text, object.start);
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let pretty = |indent: &str| {
        let lines = format!("{value:#}");
        lines.replace('\n', &format!("{newline}{indent}"))
    };
    if let Some(old) = members.iter().rfind(|member| member.name == key) {
        let new = if on_own_line(text, old.key.start) {
            pretty(line_indent(text, old.key.start))
        } else {
            value.to_string()
        };
        return Some(replace(text, old.value.clone(), &new));
    }
    let name = Value::from(key);
    Some(match members.last() {
        Some(last) if on_own_line(text, last.key.start) => {
            let indent = line_indent(text, last.key.start);
            let new = format!(",{newline}{indent}{name}: {}", pretty(indent));
            replace(text, last.value.end..last.value.end, &new)
        }
        Some(last) => {
            let new = format!(", {name}: {value}");
            replace(text, last.value.end..last.value.end, &new)
        }
        None => {
            let outer = line_indent(text, object.start);
            let indent = format!("{outer}  ");
            let new = format!(
                "{{{newline}{indent}{name}: {}{newline}{outer}}}",
                pretty(&indent)
            );
            replace(text, object, &new)
        }
    })
}

fn replace(text: &str, range: Range<usize>, new: &str) -> String {
    [&text[..range.start], new, &text[range.end..]].concat()
}

/// The spaces and tabs the line of `at` starts with.
fn line_indent(text: &str, at: usize) -> &str {
    let line = &text[text[..at].rfind('\n').map_or(0, |newline| newline + 1)..at];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

fn on_own_line(text: &str, at: usize) -> bool {
    text[..at].trim_end_matches([' ', '\t']).ends_with('\n')
}

/// The members of the object whose `{` is at `start`; none if another kind
/// of value is there.
fn members(text: &str, start: usize) -> Vec<Member> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    if bytes.get(start) != Some(&b'{') {
        return found;
    }
    let mut at = skip_space(text, start + 1);
    while bytes.get(at) == Some(&b'"') {
        let key = at..value_end(text, at);
        let colon = skip_space(text, key.end);
        let value_start = skip_space(text, colon + 1);
        let value = value_start..value_end(text, value_start);
        at = skip_space(text, value.end);
        if bytes.get(at) == Some(&b',') {
            at = skip_space(text, at + 1);
        }
        found.push(Member {
            // The key as JSON reads it: it may be written with escapes.
            name: serde_json::from_str(&text[key.clone()]).unwrap_or_default(),
            key,
            value,
        });
    }
    found
}

fn skip_space(text: &str, at: usize) -> usize {
    let rest = &text.as_bytes()[at.min(text.len())..];
    at + rest.iter().take_while(|b| b.is_ascii_whitespace()).count()
}

/// The end of the value that starts at `start`.
fn value_end(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let (mut at, mut depth, mut in_string) = (start, 0_usize, false);
    while let Some(byte) = bytes.get(at) {
        match byte {
            b'\\' if in_string => at += 1,
            b'"' => {
                in_string = !in_string;
                if !in_string && depth == 0 {
                    return at + 1;
                }
            }
            _ if in_string => {}
            b'{' | b'[' => depth += 1,
            // The end of a number or word inside an object or array.
            b'}' | b']' | b',' if depth == 0 => return at,
            b'}' | b']' => {
                depth -= 1;
                if depth == 0 {
                    return at + 1;
                }
            }
            byte if depth == 0 && byte.is_ascii_whitespace() => return at,
            _ => {}
        }
        at += 1;
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_the_named_value_changes() {
        let text = "{\n\t\"z\": 12345678901234567890123,\n\t\"s\": {\"a}\\\"\": [1, {\"b\": 2}], \"\\u0062\": 1.50},\n\t\"a\": null\n}\n";
        let new = set(text, &["s"], "b", &json!(["x"])).expect("object");
        assert_eq!(new, text.replace("1.50", "[\"x\"]"));
        let new = set(text, &["s"], "c", &json!(true)).expect("object");
        assert_eq!(new, text.replace("1.50}", "1.50, \"c\": true}"));
        let new = set(text, &[], "n", &json!({ "k": [1] })).expect("object");
        assert_eq!(
            new,
            text.replace(
                "null\n",
                "null,\n\t\"n\": {\n\t  \"k\": [\n\t    1\n\t  ]\n\t}\n"
            )
        );
        assert_eq!(set(text, &["z"], "b", &json!(1)), None);
        assert_eq!(set(text, &["missing"], "b", &json!(1)), None);
    }

    #[test]
    fn empty_objects_and_windows_line_ends_work() {
        assert_eq!(
            set("{}", &[], "a", &json!(1)).as_deref(),
            Some("{\n  \"a\": 1\n}")
        );
        assert_eq!(
            set("{\r\n  \"s\": { }\r\n}", &["s"], "a", &json!([1])).as_deref(),
            Some("{\r\n  \"s\": {\r\n    \"a\": [\r\n      1\r\n    ]\r\n  }\r\n}")
        );
    }
}
