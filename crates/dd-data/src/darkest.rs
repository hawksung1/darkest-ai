//! Lexer and typed field reader for the `.darkest` text format.
//!
//! Format (from the install survey and third-party notes, see
//! `docs/research/darkest-format.md`): one record per line,
//! `record_name: .key value value .key value ...`. Values are quoted strings
//! or bare tokens (numbers, `12%`, digit lists, words, `True`/`false`). A key
//! may have no value at all. Some files put the header on its own line and
//! one `.key value` per following line; both layouts lex the same way here.
//!
//! The lexer never fails: problems become [`Issue`](crate::Issue)s and the
//! damaged line is skipped or repaired locally, so one bad line does not take
//! the file down.

use crate::diag::{Diagnostics, IssueCode, Position, UnknownField, UnknownRecord};
use crate::values::{IntRange, MoveSpec, Percent, RankSet, TargetSpec, parse_finite};

/// One lexical token of a record body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    /// Token text; for quoted tokens without the quotes, `\"` and `\\` resolved.
    pub text: String,
    /// True if the token was written in double quotes.
    pub quoted: bool,
    /// Where the token starts.
    pub pos: Position,
}

/// A `.name value...` field of a record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawField {
    /// Name without the leading dot.
    pub name: String,
    /// Position of the dot.
    pub pos: Position,
    /// Value tokens in order (possibly none).
    pub tokens: Vec<Token>,
}

/// A `name: .a 1 .b 2` record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawRecord {
    /// Header without the colon.
    pub name: String,
    /// Position of the header.
    pub pos: Position,
    /// Fields in file order.
    pub fields: Vec<RawField>,
}

/// A parsed value of unknown schema (used for fields the parsers keep as-is).
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// Quoted string.
    Str(String),
    /// Bare word (identifier-like).
    Word(String),
    /// Integer.
    Int(i64),
    /// Decimal number.
    Float(f64),
    /// Percentage as a fraction.
    Percent(f64),
    /// `true` / `false` (any case).
    Bool(bool),
}

impl Value {
    /// Classifies a token.
    pub fn from_token(t: &Token) -> Value {
        if t.quoted {
            return Value::Str(t.text.clone());
        }
        let s = t.text.as_str();
        if s.eq_ignore_ascii_case("true") {
            return Value::Bool(true);
        }
        if s.eq_ignore_ascii_case("false") {
            return Value::Bool(false);
        }
        if let Some(p) = Percent::parse(s) {
            return Value::Percent(p.fraction());
        }
        if let Ok(i) = s.parse::<i64>() {
            return Value::Int(i);
        }
        if let Some(f) = parse_finite(s) {
            return Value::Float(f);
        }
        Value::Word(s.to_owned())
    }

    /// Text of a `Str` or `Word`.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Value::Str(s) | Value::Word(s) => Some(s),
            _ => None,
        }
    }
}

/// A field kept without interpretation.
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    /// Field name without the dot.
    pub name: String,
    /// Values in order (possibly none: a valueless flag).
    pub values: Vec<Value>,
}

/// An ordered bag of [`Param`]s with typed lookups. Used for fields a record
/// type does not model (so nothing is silently dropped) and for open-ended
/// records such as effects.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Params(pub Vec<Param>);

impl Params {
    /// True if no field is present.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Number of fields.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// All values of the last field called `name`.
    pub fn get(&self, name: &str) -> Option<&[Value]> {
        self.0
            .iter()
            .rev()
            .find(|p| p.name == name)
            .map(|p| p.values.as_slice())
    }

    /// True if the field exists (with or without values).
    pub fn contains(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// Single integer value.
    pub fn int(&self, name: &str) -> Option<i64> {
        match self.get(name)? {
            [Value::Int(i)] => Some(*i),
            _ => None,
        }
    }

    /// Single numeric value (integer, decimal).
    pub fn float(&self, name: &str) -> Option<f64> {
        match self.get(name)? {
            [Value::Int(i)] => Some(*i as f64),
            [Value::Float(f)] => Some(*f),
            _ => None,
        }
    }

    /// Single percentage as a fraction.
    pub fn percent(&self, name: &str) -> Option<f64> {
        match self.get(name)? {
            [Value::Percent(p)] => Some(*p),
            _ => None,
        }
    }

    /// Flag semantics: a valueless field is `true`; `true`/`false` as written;
    /// `None` if absent or not a flag. A valueless flag meaning "set" comes
    /// from third-party notes (unverified).
    pub fn flag(&self, name: &str) -> Option<bool> {
        match self.get(name)? {
            [] => Some(true),
            [Value::Bool(b)] => Some(*b),
            _ => None,
        }
    }

    /// All string/word values of a field (numbers are skipped).
    pub fn words(&self, name: &str) -> Option<Vec<String>> {
        let vals = self.get(name)?;
        Some(
            vals.iter()
                .filter_map(|v| v.as_text().map(str::to_owned))
                .collect(),
        )
    }
}

/// A record kept without interpretation (record types no parser models).
#[derive(Debug, Clone, PartialEq)]
pub struct GenericRecord {
    /// Header without the colon.
    pub name: String,
    /// Position of the header.
    pub pos: Position,
    /// All fields.
    pub params: Params,
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Splits `text` into records. Never fails; problems go to `diag`.
pub fn lex(text: &str, diag: &mut Diagnostics) -> Vec<RawRecord> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut records: Vec<RawRecord> = Vec::new();
    let mut orphan_line_reported = 0u32;

    for (idx, line) in text.split('\n').enumerate() {
        let line_no = idx as u32 + 1;
        let chars: Vec<char> = line.chars().collect();
        let n = chars.len();
        let mut i = 0usize;
        let mut first = true;
        loop {
            while i < n && chars[i].is_whitespace() {
                i += 1;
            }
            if i >= n {
                break;
            }
            let pos = Position {
                line: line_no,
                column: i as u32 + 1,
            };
            // Comment and separator lines. The real install has `//...`,
            // `/-----` (one slash) and `-----` rulers between records; `#`
            // is tolerated for mod files.
            if first
                && (chars[i] == '#'
                    || chars[i] == '/'
                    || (chars[i] == '-' && chars.get(i + 1) == Some(&'-')))
            {
                break; // comment line
            }
            // `.target "x". chance 100%`: a lone dot followed by spaces and a
            // name (a typo in the real install). Read it as the field
            // `.chance` and warn, instead of storing `.` and `chance` as
            // values of the previous field.
            if chars[i] == '.' && chars.get(i + 1).is_some_and(|c| c.is_whitespace()) {
                let mut j = i + 1;
                while j < n && chars[j].is_whitespace() {
                    j += 1;
                }
                if j < n && is_ident_start(chars[j]) && !first {
                    let start = j;
                    while j < n && is_ident_char(chars[j]) {
                        j += 1;
                    }
                    let name: String = chars[start..j].iter().collect();
                    diag.warn(
                        IssueCode::StrayValue,
                        Some(pos),
                        format!("`. {name}`: space after the dot; read as the field `.{name}`"),
                    );
                    if let Some(rec) = records.last_mut() {
                        rec.fields.push(RawField {
                            name,
                            pos,
                            tokens: Vec::new(),
                        });
                    }
                    i = j;
                    first = false;
                    continue;
                }
            }
            let c = chars[i];
            // --- classify the next token ---
            if c == '"' {
                i += 1;
                let mut s = String::new();
                let mut closed = false;
                while i < n {
                    match chars[i] {
                        '"' => {
                            closed = true;
                            i += 1;
                            break;
                        }
                        '\\' if matches!(chars.get(i + 1), Some('"') | Some('\\')) => {
                            s.push(chars[i + 1]);
                            i += 2;
                        }
                        ch => {
                            s.push(ch);
                            i += 1;
                        }
                    }
                }
                if !closed {
                    diag.error(
                        IssueCode::UnterminatedString,
                        Some(pos),
                        "string literal is not closed before the end of the line",
                    );
                }
                let tok = Token {
                    text: s,
                    quoted: true,
                    pos,
                };
                if !push_value(&mut records, tok, first, diag) {
                    break;
                }
            } else if c == '.' && chars.get(i + 1).is_some_and(|&d| is_ident_start(d)) {
                i += 1;
                let start = i;
                while i < n && is_ident_char(chars[i]) {
                    i += 1;
                }
                let name: String = chars[start..i].iter().collect();
                match records.last_mut() {
                    Some(rec) => rec.fields.push(RawField {
                        name,
                        pos,
                        tokens: Vec::new(),
                    }),
                    None => {
                        if orphan_line_reported != line_no {
                            orphan_line_reported = line_no;
                            diag.error(
                                IssueCode::FieldWithoutRecord,
                                Some(pos),
                                format!("field `.{name}` appears before any record header"),
                            );
                        }
                    }
                }
            } else {
                let start = i;
                while i < n {
                    let ch = chars[i];
                    if ch.is_whitespace() || ch == '"' {
                        break;
                    }
                    // `1234.next_field` and `false.next_field`: a dot followed
                    // by a letter starts a new field even without a space.
                    if ch == '.'
                        && i > start
                        && chars.get(i + 1).is_some_and(|&d| is_ident_start(d))
                    {
                        break;
                    }
                    i += 1;
                }
                let word: String = chars[start..i].iter().collect();
                if first && word.len() > 1 && word.ends_with(':') && !word.starts_with('.') {
                    let name = &word[..word.len() - 1];
                    if name.chars().all(is_ident_char) {
                        records.push(RawRecord {
                            name: name.to_owned(),
                            pos,
                            fields: Vec::new(),
                        });
                    } else {
                        diag.error(
                            IssueCode::BadRecordName,
                            Some(pos),
                            format!("`{name}` is not a valid record name"),
                        );
                        break;
                    }
                } else {
                    let tok = Token {
                        text: word,
                        quoted: false,
                        pos,
                    };
                    if !push_value(&mut records, tok, first, diag) {
                        break;
                    }
                }
            }
            first = false;
        }
    }
    records
}

/// Attaches a value token to the last field. Returns false when the rest of
/// the line should be skipped.
fn push_value(
    records: &mut [RawRecord],
    tok: Token,
    first_on_line: bool,
    diag: &mut Diagnostics,
) -> bool {
    if first_on_line {
        diag.error(
            IssueCode::ExpectedHeader,
            Some(tok.pos),
            format!(
                "line should start with `record_name:` or `.field`, found `{}`",
                tok.text
            ),
        );
        return false;
    }
    match records.last_mut().and_then(|r| r.fields.last_mut()) {
        Some(field) => field.tokens.push(tok),
        None => diag.warn(
            IssueCode::StrayValue,
            Some(tok.pos),
            format!("value `{}` is not attached to any field", tok.text),
        ),
    }
    true
}

/// Typed access to one record's fields. Tracks which fields were consumed so
/// the rest can be reported as unknown and kept as [`Params`].
pub(crate) struct Reader<'r, 'd> {
    rec: &'r RawRecord,
    used: Vec<bool>,
    diag: &'d mut Diagnostics,
    scope: &'static str,
}

impl<'r, 'd> Reader<'r, 'd> {
    pub(crate) fn new(rec: &'r RawRecord, scope: &'static str, diag: &'d mut Diagnostics) -> Self {
        Reader {
            used: vec![false; rec.fields.len()],
            rec,
            diag,
            scope,
        }
    }

    pub(crate) fn diag(&mut self) -> &mut Diagnostics {
        self.diag
    }

    /// Finds the last field called `name` and marks all of them used.
    pub(crate) fn find(&mut self, name: &str) -> Option<&'r RawField> {
        let rec = self.rec;
        let mut found: Option<&'r RawField> = None;
        let mut count = 0;
        for (i, f) in rec.fields.iter().enumerate() {
            if f.name == name {
                self.used[i] = true;
                found = Some(f);
                count += 1;
            }
        }
        if count > 1
            && let Some(f) = found
        {
            self.diag.warn(
                IssueCode::DuplicateField,
                Some(f.pos),
                format!("field `.{name}` is written {count} times; the last one is used"),
            );
        }
        found
    }

    fn bad(&mut self, f: &RawField, msg: String) {
        self.diag.error(
            IssueCode::BadValue,
            Some(f.pos),
            format!("`.{}`: {msg}", f.name),
        );
    }

    /// One token, quoted or bare.
    pub(crate) fn string(&mut self, name: &str) -> Option<String> {
        let f = self.find(name)?;
        match f.tokens.as_slice() {
            [t] => Some(t.text.clone()),
            other => {
                self.bad(f, format!("expected one value, found {}", other.len()));
                None
            }
        }
    }

    /// The first quoted token; further tokens are ignored with a warning. For
    /// fields such as an effect's `.target "performer" target`, where the
    /// real install has a stray bare word after the quoted value.
    pub(crate) fn first_string(&mut self, name: &str) -> Option<String> {
        let f = self.find(name)?;
        match f.tokens.as_slice() {
            [] => {
                self.bad(f, "expected one value, found 0".to_owned());
                None
            }
            [t] => Some(t.text.clone()),
            [t, rest @ ..] => {
                let extra: Vec<&str> = rest.iter().map(|t| t.text.as_str()).collect();
                self.diag.warn(
                    IssueCode::StrayValue,
                    Some(f.pos),
                    format!(
                        "`.{}`: extra value(s) `{}` after `{}` ignored",
                        f.name,
                        extra.join(" "),
                        t.text
                    ),
                );
                Some(t.text.clone())
            }
        }
    }

    /// Like [`Reader::int`], but a field written with no value (`.count` at
    /// the end of a `loot:` line in the real install) gives `None` without
    /// an issue: the value is absent, not defaulted.
    pub(crate) fn int_or_empty<T: TryFrom<i64>>(&mut self, name: &str) -> Option<T> {
        let rec = self.rec;
        let last = rec.fields.iter().rev().find(|f| f.name == name)?;
        if last.tokens.is_empty() {
            self.find(name);
            return None;
        }
        self.int(name)
    }

    /// Zero or more tokens (quoted or bare). Empty quoted strings are dropped
    /// (`.effect ""` means no effect).
    pub(crate) fn strings(&mut self, name: &str) -> Option<Vec<String>> {
        let f = self.find(name)?;
        Some(
            f.tokens
                .iter()
                .filter(|t| !(t.quoted && t.text.is_empty()))
                .map(|t| t.text.clone())
                .collect(),
        )
    }

    /// One integer converted into `T`.
    pub(crate) fn int<T: TryFrom<i64>>(&mut self, name: &str) -> Option<T> {
        let f = self.find(name)?;
        let [t] = f.tokens.as_slice() else {
            self.bad(
                f,
                format!("expected one integer, found {} values", f.tokens.len()),
            );
            return None;
        };
        match t.text.parse::<i64>().ok().and_then(|v| T::try_from(v).ok()) {
            Some(v) if !t.quoted => Some(v),
            _ => {
                self.bad(f, format!("`{}` is not an integer in range", t.text));
                None
            }
        }
    }

    /// One decimal number.
    pub(crate) fn float(&mut self, name: &str) -> Option<f64> {
        let f = self.find(name)?;
        let [t] = f.tokens.as_slice() else {
            self.bad(
                f,
                format!("expected one number, found {} values", f.tokens.len()),
            );
            return None;
        };
        match parse_finite(&t.text) {
            Some(v) if !t.quoted => Some(v),
            _ => {
                self.bad(f, format!("`{}` is not a number", t.text));
                None
            }
        }
    }

    /// One percentage such as `72.5%`.
    pub(crate) fn percent(&mut self, name: &str) -> Option<Percent> {
        let f = self.find(name)?;
        let [t] = f.tokens.as_slice() else {
            self.bad(
                f,
                format!("expected one percentage, found {} values", f.tokens.len()),
            );
            return None;
        };
        match Percent::parse(&t.text) {
            Some(v) if !t.quoted => Some(v),
            _ => {
                self.bad(f, format!("`{}` is not a percentage like `12.5%`", t.text));
                None
            }
        }
    }

    /// A flag: no value means set (unverified convention), otherwise
    /// `true`/`false` in any case.
    pub(crate) fn flag(&mut self, name: &str) -> Option<bool> {
        let f = self.find(name)?;
        match f.tokens.as_slice() {
            [] => Some(true),
            [t] if !t.quoted && t.text.eq_ignore_ascii_case("true") => Some(true),
            [t] if !t.quoted && t.text.eq_ignore_ascii_case("false") => Some(false),
            _ => {
                self.bad(f, "expected `true` or `false`".to_owned());
                None
            }
        }
    }

    /// Two integers (`.dmg 6 12`, `.heal 1 2`).
    pub(crate) fn int_range(&mut self, name: &str) -> Option<IntRange> {
        let f = self.find(name)?;
        let parsed = match f.tokens.as_slice() {
            [a, b] if !a.quoted && !b.quoted => a
                .text
                .parse::<i32>()
                .ok()
                .zip(b.text.parse::<i32>().ok())
                .map(|(min, max)| IntRange { min, max }),
            _ => None,
        };
        if parsed.is_none() {
            self.bad(f, "expected two integers".to_owned());
        }
        parsed
    }

    /// Two small integers (`.move 1 0`).
    pub(crate) fn move_spec(&mut self, name: &str) -> Option<MoveSpec> {
        let f = self.find(name)?;
        let parsed = match f.tokens.as_slice() {
            [a, b] if !a.quoted && !b.quoted => a
                .text
                .parse::<u8>()
                .ok()
                .zip(b.text.parse::<u8>().ok())
                .map(|(backward, forward)| MoveSpec { backward, forward }),
            _ => None,
        };
        if parsed.is_none() {
            self.bad(f, "expected two small non-negative integers".to_owned());
        }
        parsed
    }

    /// Digits 1..=4 (`.launch 4321`). No value gives the empty set.
    pub(crate) fn ranks(&mut self, name: &str) -> Option<RankSet> {
        let f = self.find(name)?;
        match f.tokens.as_slice() {
            [] => Some(RankSet::EMPTY),
            [t] if !t.quoted => match RankSet::from_digits(&t.text) {
                Ok(r) => Some(r),
                Err(c) => {
                    self.bad(f, format!("`{}`: `{c}` is not a rank 1-4", t.text));
                    None
                }
            },
            _ => {
                self.bad(f, "expected one rank list like `4321`".to_owned());
                None
            }
        }
    }

    /// `[@~?]*` plus digits (`.target ~@123`). No value gives an empty spec.
    pub(crate) fn target(&mut self, name: &str) -> Option<TargetSpec> {
        let f = self.find(name)?;
        match f.tokens.as_slice() {
            [] => Some(TargetSpec::default()),
            // A stray backtick before the list (`` `@4321 ``) occurs in the
            // real install; it is dropped with a warning.
            [t] if !t.quoted && t.text.contains('`') => {
                let cleaned: String = t.text.chars().filter(|&c| c != '`').collect();
                match TargetSpec::parse(&cleaned) {
                    Ok(r) => {
                        self.diag.warn(
                            IssueCode::StrayValue,
                            Some(f.pos),
                            format!("`.{}`: stray backtick in `{}` ignored", f.name, t.text),
                        );
                        Some(r)
                    }
                    Err(c) => {
                        self.bad(
                            f,
                            format!("`{}`: unexpected `{c}` in a target list", t.text),
                        );
                        None
                    }
                }
            }
            [t] if !t.quoted => match TargetSpec::parse(&t.text) {
                Ok(r) => Some(r),
                Err(c) => {
                    self.bad(
                        f,
                        format!("`{}`: unexpected `{c}` in a target list", t.text),
                    );
                    None
                }
            },
            _ => {
                self.bad(f, "expected one target list like `~@123`".to_owned());
                None
            }
        }
    }

    /// Consumes everything left. Fields not in `known` are reported as
    /// unknown; all are returned so no data is lost.
    pub(crate) fn finish(self, known: &[&str]) -> Params {
        let mut out = Vec::new();
        for (i, f) in self.rec.fields.iter().enumerate() {
            if self.used[i] {
                continue;
            }
            if !known.contains(&f.name.as_str()) {
                self.diag.unknown_fields.push(UnknownField {
                    scope: self.scope,
                    name: f.name.clone(),
                    pos: Some(f.pos),
                    path: None,
                    file: None,
                });
            }
            out.push(Param {
                name: f.name.clone(),
                values: f.tokens.iter().map(Value::from_token).collect(),
            });
        }
        Params(out)
    }
}

/// Records an unmodelled record kind and keeps it as a [`GenericRecord`].
pub(crate) fn keep_generic(
    rec: &RawRecord,
    scope: &'static str,
    diag: &mut Diagnostics,
) -> GenericRecord {
    diag.unknown_records.push(UnknownRecord {
        scope,
        name: rec.name.clone(),
        pos: Some(rec.pos),
        file: None,
    });
    let params = Params(
        rec.fields
            .iter()
            .map(|f| Param {
                name: f.name.clone(),
                values: f.tokens.iter().map(Value::from_token).collect(),
            })
            .collect(),
    );
    GenericRecord {
        name: rec.name.clone(),
        pos: rec.pos,
        params,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lex_ok(text: &str) -> (Vec<RawRecord>, Diagnostics) {
        let mut d = Diagnostics::new();
        let r = lex(text, &mut d);
        (r, d)
    }

    #[test]
    fn lexes_one_line_record() {
        let (r, d) = lex_ok(
            "combat_skill: .id \"x\" .level 1 .atk 72.5% .launch 4321 .target ~123 .dmg 2 4\r\n",
        );
        assert!(d.issues.is_empty(), "{:?}", d.issues);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].name, "combat_skill");
        let names: Vec<_> = r[0].fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["id", "level", "atk", "launch", "target", "dmg"]);
        assert_eq!(r[0].fields[5].tokens.len(), 2);
        assert_eq!(r[0].fields[2].tokens[0].text, "72.5%");
    }

    #[test]
    fn decimal_is_not_a_field_but_glued_key_is() {
        let (r, d) = lex_ok("a: .atk 72.5% .x false.required_hp 0 0.40 .name \"A\".target t");
        assert!(d.issues.is_empty());
        let names: Vec<_> = r[0].fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["atk", "x", "required_hp", "name", "target"]);
        assert_eq!(r[0].fields[2].tokens[1].text, "0.40");
    }

    #[test]
    fn valueless_fields_and_block_layout() {
        let (r, d) = lex_ok(
            "map:\n.size short\n.hallway_battle 2 4\n\neffect: .name a .shuffletarget  .chance 100%",
        );
        assert!(d.issues.is_empty(), "{:?}", d.issues);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].fields.len(), 2);
        assert!(r[1].fields[1].tokens.is_empty());
        assert_eq!(r[1].fields[1].name, "shuffletarget");
    }

    #[test]
    fn positions_are_one_based_chars() {
        let (r, _) = lex_ok("\n  é: .a 1\nweapon: .name \"é\" .dmg 6 12");
        // `é:` is a valid-looking header? only ASCII identifier chars are allowed.
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].pos, Position { line: 3, column: 1 });
        assert_eq!(
            r[0].fields[1].pos,
            Position {
                line: 3,
                column: 19
            }
        );
    }

    #[test]
    fn errors_are_reported_and_recovered() {
        let (r, d) = lex_ok(
            ".orphan 1\nweapon: .name \"unclosed .atk 0%\nbad line here\nweapon: .name ok\nstray: foo .x 1\n# comment\n// comment\n",
        );
        let codes: Vec<_> = d.issues.iter().map(|i| i.code).collect();
        assert!(codes.contains(&IssueCode::FieldWithoutRecord));
        assert!(codes.contains(&IssueCode::UnterminatedString));
        assert!(codes.contains(&IssueCode::ExpectedHeader));
        assert!(codes.contains(&IssueCode::StrayValue));
        // The unterminated string swallowed the rest of its line only.
        assert_eq!(r.iter().filter(|r| r.name == "weapon").count(), 2);
        let unterminated = d
            .issues
            .iter()
            .find(|i| i.code == IssueCode::UnterminatedString)
            .unwrap();
        assert_eq!(
            unterminated.pos,
            Some(Position {
                line: 2,
                column: 15
            })
        );
    }

    #[test]
    fn bom_and_escapes() {
        let (r, d) = lex_ok("\u{feff}a: .s \"he said \\\"hi\\\"\"");
        assert!(d.issues.is_empty());
        assert_eq!(r[0].fields[0].tokens[0].text, "he said \"hi\"");
    }

    #[test]
    fn value_classification() {
        let t = |s: &str, q: bool| Token {
            text: s.into(),
            quoted: q,
            pos: Position::default(),
        };
        assert_eq!(Value::from_token(&t("12", false)), Value::Int(12));
        assert_eq!(Value::from_token(&t("12", true)), Value::Str("12".into()));
        assert_eq!(Value::from_token(&t("1.5", false)), Value::Float(1.5));
        assert_eq!(Value::from_token(&t("50%", false)), Value::Percent(0.5));
        assert_eq!(Value::from_token(&t("True", false)), Value::Bool(true));
        assert_eq!(
            Value::from_token(&t("beast", false)),
            Value::Word("beast".into())
        );
        assert_eq!(
            Value::from_token(&t("nan", false)),
            Value::Word("nan".into())
        );
    }

    #[test]
    fn reader_typed_getters_and_errors() {
        let (r, mut d) = lex_ok(
            "s: .id \"a\" .n 5 .bad 5x .p 10% .r 6 12 .f .t ~@12 .l 4321 .m 1 0 .dup 1 .dup 2 .extra 7",
        );
        let mut rd = Reader::new(&r[0], "test", &mut d);
        assert_eq!(rd.string("id").as_deref(), Some("a"));
        assert_eq!(rd.int::<u8>("n"), Some(5));
        assert_eq!(rd.int::<u8>("bad"), None);
        assert_eq!(rd.percent("p").unwrap().fraction(), 0.1);
        assert_eq!(rd.int_range("r"), Some(IntRange { min: 6, max: 12 }));
        assert_eq!(rd.flag("f"), Some(true));
        assert!(rd.target("t").unwrap().is_area());
        assert_eq!(rd.ranks("l").unwrap().len(), 4);
        assert_eq!(
            rd.move_spec("m"),
            Some(MoveSpec {
                backward: 1,
                forward: 0
            })
        );
        assert_eq!(rd.int::<i32>("dup"), Some(2));
        assert_eq!(rd.int::<i32>("missing"), None);
        let rest = rd.finish(&[]);
        assert_eq!(rest.int("extra"), Some(7));
        assert_eq!(rest.len(), 1);
        let codes: Vec<_> = d.issues.iter().map(|i| i.code).collect();
        assert_eq!(codes, [IssueCode::BadValue, IssueCode::DuplicateField]);
        assert_eq!(d.unknown_fields.len(), 1);
        assert_eq!(d.unknown_fields[0].name, "extra");
    }

    #[test]
    fn int_overflow_is_an_error_not_a_wrap() {
        let (r, mut d) = lex_ok("s: .n 300 .m -1 .q \"5\"");
        let mut rd = Reader::new(&r[0], "test", &mut d);
        assert_eq!(rd.int::<u8>("n"), None);
        assert_eq!(rd.int::<u8>("m"), None);
        assert_eq!(rd.int::<u8>("q"), None);
        assert_eq!(d.error_count(), 3);
    }
}
