//! Helpers for the JSON data files.
//!
//! The files are parsed into `serde_json::Value` and then read field by field,
//! so one wrongly typed field costs only that field (reported with its JSON
//! path), not the whole entry or file. Fields that are not read are kept in an
//! `extra` map and reported as unknown.

use std::collections::BTreeSet;

use serde_json::{Map, Value};

use crate::diag::{Diagnostics, IssueCode, Severity, UnknownField};

pub(crate) type JsonMap = Map<String, Value>;

/// Parses `text` as a JSON object. Errors carry line and column.
pub(crate) fn parse_root(text: &str, diag: &mut Diagnostics) -> Option<JsonMap> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(m)) => Some(m),
        Ok(other) => {
            diag.json_issue(
                Severity::Error,
                IssueCode::JsonShape,
                "$",
                format!(
                    "expected a JSON object at the top level, found {}",
                    type_name(&other)
                ),
            );
            None
        }
        Err(e) => {
            diag.error(
                IssueCode::JsonSyntax,
                Some(crate::diag::Position {
                    line: (e.line() as u32).max(1),
                    column: (e.column() as u32).max(1),
                }),
                e.to_string(),
            );
            None
        }
    }
}

pub(crate) fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

/// Reads `root[key]` as an array of objects. Elements that are not objects
/// are reported and skipped. Other top-level keys are reported as unknown
/// under `scope` (keys in `known` are not).
pub(crate) fn entries<'a>(
    root: &'a JsonMap,
    key: &str,
    scope: &'static str,
    known: &[&str],
    diag: &mut Diagnostics,
) -> Vec<(usize, &'a JsonMap)> {
    for k in root.keys() {
        if k != key && !known.contains(&k.as_str()) {
            diag.unknown_fields.push(UnknownField {
                scope,
                name: k.clone(),
                pos: None,
                path: Some(k.clone()),
                file: None,
            });
        }
    }
    let Some(v) = root.get(key) else {
        diag.json_issue(
            Severity::Error,
            IssueCode::JsonShape,
            "$",
            format!("missing top-level key `{key}`"),
        );
        return Vec::new();
    };
    let Value::Array(items) = v else {
        diag.json_issue(
            Severity::Error,
            IssueCode::JsonShape,
            key,
            format!("expected an array, found {}", type_name(v)),
        );
        return Vec::new();
    };
    let mut out = Vec::new();
    for (i, item) in items.iter().enumerate() {
        match item {
            Value::Object(m) => out.push((i, m)),
            other => diag.json_issue(
                Severity::Error,
                IssueCode::JsonShape,
                &format!("{key}[{i}]"),
                format!("expected an object, found {}", type_name(other)),
            ),
        }
    }
    out
}

/// Typed access to one JSON object.
pub(crate) struct JReader<'a, 'd> {
    obj: &'a JsonMap,
    used: BTreeSet<&'a str>,
    path: String,
    scope: &'static str,
    diag: &'d mut Diagnostics,
}

impl<'a, 'd> JReader<'a, 'd> {
    pub(crate) fn new(
        obj: &'a JsonMap,
        path: String,
        scope: &'static str,
        diag: &'d mut Diagnostics,
    ) -> Self {
        JReader {
            obj,
            used: BTreeSet::new(),
            path,
            scope,
            diag,
        }
    }

    pub(crate) fn child_path(&self, key: &str) -> String {
        format!("{}.{key}", self.path)
    }

    pub(crate) fn index_path(&self, key: &str, i: usize) -> String {
        format!("{}.{key}[{i}]", self.path)
    }

    pub(crate) fn diag(&mut self) -> &mut Diagnostics {
        self.diag
    }

    fn take(&mut self, key: &str) -> Option<&'a Value> {
        let (k, v) = self.obj.get_key_value(key)?;
        self.used.insert(k.as_str());
        if v.is_null() { None } else { Some(v) }
    }

    fn bad(&mut self, key: &str, want: &str, got: &Value) {
        let path = self.child_path(key);
        self.diag.json_issue(
            Severity::Error,
            IssueCode::BadValue,
            &path,
            format!("expected {want}, found {}", type_name(got)),
        );
    }

    pub(crate) fn string(&mut self, key: &str) -> Option<String> {
        match self.take(key)? {
            Value::String(s) => Some(s.clone()),
            other => {
                self.bad(key, "a string", other);
                None
            }
        }
    }

    pub(crate) fn f64(&mut self, key: &str) -> Option<f64> {
        match self.take(key)? {
            Value::Number(n) => n.as_f64(),
            other => {
                self.bad(key, "a number", other);
                None
            }
        }
    }

    pub(crate) fn bool(&mut self, key: &str) -> Option<bool> {
        match self.take(key)? {
            Value::Bool(b) => Some(*b),
            other => {
                self.bad(key, "a boolean", other);
                None
            }
        }
    }

    /// An array of strings; non-string elements are reported and skipped.
    pub(crate) fn strings(&mut self, key: &str) -> Option<Vec<String>> {
        match self.take(key)? {
            Value::Array(a) => {
                let mut out = Vec::new();
                for (i, v) in a.iter().enumerate() {
                    match v {
                        Value::String(s) => out.push(s.clone()),
                        other => {
                            let path = self.index_path(key, i);
                            self.diag.json_issue(
                                Severity::Error,
                                IssueCode::BadValue,
                                &path,
                                format!("expected a string, found {}", type_name(other)),
                            );
                        }
                    }
                }
                Some(out)
            }
            other => {
                self.bad(key, "an array of strings", other);
                None
            }
        }
    }

    pub(crate) fn object(&mut self, key: &str) -> Option<&'a JsonMap> {
        match self.take(key)? {
            Value::Object(m) => Some(m),
            other => {
                self.bad(key, "an object", other);
                None
            }
        }
    }

    /// An array of objects with their indices; other elements are reported.
    pub(crate) fn objects(&mut self, key: &str) -> Vec<(usize, &'a JsonMap)> {
        let Some(v) = self.take(key) else {
            return Vec::new();
        };
        let Value::Array(a) = v else {
            self.bad(key, "an array", v);
            return Vec::new();
        };
        let mut out = Vec::new();
        for (i, item) in a.iter().enumerate() {
            match item {
                Value::Object(m) => out.push((i, m)),
                other => {
                    let path = self.index_path(key, i);
                    self.diag.json_issue(
                        Severity::Error,
                        IssueCode::BadValue,
                        &path,
                        format!("expected an object, found {}", type_name(other)),
                    );
                }
            }
        }
        out
    }

    /// An array of numbers; other elements are reported and skipped.
    pub(crate) fn numbers(&mut self, key: &str) -> Option<Vec<f64>> {
        match self.take(key)? {
            Value::Array(a) => {
                let mut out = Vec::new();
                for (i, v) in a.iter().enumerate() {
                    match v.as_f64() {
                        Some(n) => out.push(n),
                        None => {
                            let path = self.index_path(key, i);
                            self.diag.json_issue(
                                Severity::Error,
                                IssueCode::BadValue,
                                &path,
                                format!("expected a number, found {}", type_name(v)),
                            );
                        }
                    }
                }
                Some(out)
            }
            other => {
                self.bad(key, "an array of numbers", other);
                None
            }
        }
    }

    /// Returns every key that was not read, reporting each as unknown.
    pub(crate) fn finish(self) -> JsonMap {
        let mut extra = JsonMap::new();
        for (k, v) in self.obj {
            if self.used.contains(k.as_str()) {
                continue;
            }
            self.diag.unknown_fields.push(UnknownField {
                scope: self.scope,
                name: k.clone(),
                pos: None,
                path: Some(format!("{}.{k}", self.path)),
                file: None,
            });
            extra.insert(k.clone(), v.clone());
        }
        extra
    }
}

/// Reports a missing required key.
pub(crate) fn missing_key(diag: &mut Diagnostics, path: &str, key: &str) {
    diag.json_issue(
        Severity::Error,
        IssueCode::MissingField,
        path,
        format!("entry has no `{key}`; the entry was skipped"),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syntax_error_has_position() {
        let mut d = Diagnostics::new();
        assert!(parse_root("{\n  \"a\": [1,\n  oops]\n}", &mut d).is_none());
        let p = d.issues[0].pos.unwrap();
        assert_eq!(p.line, 3);
        assert_eq!(d.issues[0].code, IssueCode::JsonSyntax);
    }

    #[test]
    fn non_object_root_and_bom() {
        let mut d = Diagnostics::new();
        assert!(parse_root("[1]", &mut d).is_none());
        assert_eq!(d.issues[0].code, IssueCode::JsonShape);
        let mut d = Diagnostics::new();
        assert!(parse_root("\u{feff}{\"a\":1}", &mut d).is_some());
        assert!(d.issues.is_empty());
    }

    #[test]
    fn reader_types_nulls_and_unknowns() {
        let root: Value = serde_json::from_str(
            r#"{"a":"x","n":1.5,"b":true,"s":["p",2],"z":null,"o":{"q":1},"mystery":[1],"bad":"str"}"#,
        )
        .unwrap();
        let obj = root.as_object().unwrap();
        let mut d = Diagnostics::new();
        let mut r = JReader::new(obj, "e[0]".into(), "test", &mut d);
        assert_eq!(r.string("a").as_deref(), Some("x"));
        assert_eq!(r.f64("n"), Some(1.5));
        assert_eq!(r.bool("b"), Some(true));
        assert_eq!(r.strings("s"), Some(vec!["p".to_owned()]));
        assert_eq!(r.string("z"), None);
        assert!(r.object("o").is_some());
        assert_eq!(r.f64("bad"), None);
        let extra = r.finish();
        assert_eq!(extra.len(), 1);
        assert_eq!(d.error_count(), 2);
        assert_eq!(d.issues[0].path.as_deref(), Some("e[0].s[1]"));
        assert_eq!(d.unknown_fields[0].path.as_deref(), Some("e[0].mystery"));
    }
}
