//! Diagnostics shared by every parser: positions, issues, unknown-field
//! bookkeeping and the aggregated [`LoadReport`].
//!
//! The parsers are "strict but recoverable": a malformed value never panics
//! and never gets replaced by a guessed default. It produces an [`Issue`] with
//! the best position available and the affected field is left as `None`
//! (CLAUDE.md rule 3). Fields and records the parser does not know are kept
//! (`extra` / `other_records`) and counted in the report, so a run against a
//! real install shows exactly what the parser has not seen before.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

/// A 1-based line and column (columns count characters, not bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Position {
    /// 1-based line number.
    pub line: u32,
    /// 1-based column, counted in characters.
    pub column: u32,
}

impl fmt::Display for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.column)
    }
}

/// How serious an [`Issue`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// Odd but harmless input (duplicate field, stray value). Data is intact.
    Warning,
    /// Data was lost or could not be read (bad value, missing id, bad JSON).
    Error,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Severity::Warning => "warning",
            Severity::Error => "error",
        })
    }
}

/// Machine-readable category of an [`Issue`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IssueCode {
    /// The file could not be read.
    Io,
    /// The file is not valid UTF-8 (decoded lossily) or looks binary.
    Encoding,
    /// A `"` string literal was not closed on its line.
    UnterminatedString,
    /// A line did not start with a record header or a `.field`.
    ExpectedHeader,
    /// A `.field` appeared before any record header.
    FieldWithoutRecord,
    /// A value appeared where no field could take it.
    StrayValue,
    /// A record name is not a plain identifier.
    BadRecordName,
    /// A required field is missing; the record was dropped.
    MissingField,
    /// A field value has the wrong type or shape; the field was left unset.
    BadValue,
    /// A field was written more than once; the last one wins.
    DuplicateField,
    /// A record that may appear once appeared again; the first one is kept.
    DuplicateRecord,
    /// An id was defined twice; the first definition is kept.
    DuplicateId,
    /// A JSON file is not syntactically valid JSON.
    JsonSyntax,
    /// A JSON file is valid JSON but not the expected shape.
    JsonShape,
}

impl IssueCode {
    /// Stable short name, used in reports.
    pub fn as_str(self) -> &'static str {
        match self {
            IssueCode::Io => "io",
            IssueCode::Encoding => "encoding",
            IssueCode::UnterminatedString => "unterminated-string",
            IssueCode::ExpectedHeader => "expected-header",
            IssueCode::FieldWithoutRecord => "field-without-record",
            IssueCode::StrayValue => "stray-value",
            IssueCode::BadRecordName => "bad-record-name",
            IssueCode::MissingField => "missing-field",
            IssueCode::BadValue => "bad-value",
            IssueCode::DuplicateField => "duplicate-field",
            IssueCode::DuplicateRecord => "duplicate-record",
            IssueCode::DuplicateId => "duplicate-id",
            IssueCode::JsonSyntax => "json-syntax",
            IssueCode::JsonShape => "json-shape",
        }
    }
}

/// One problem found while reading game data.
#[derive(Debug, Clone, PartialEq)]
pub struct Issue {
    /// Warning or error.
    pub severity: Severity,
    /// Category.
    pub code: IssueCode,
    /// File the problem is in (relative to the install root when loaded with
    /// `load_dir`; `None` for text parsed directly).
    pub file: Option<PathBuf>,
    /// Line and column for `.darkest` text and JSON syntax errors.
    pub pos: Option<Position>,
    /// JSON path of the offending entry (for example
    /// `monster_brains[3].skill_selection_desires[1]`).
    pub path: Option<String>,
    /// Human-readable description.
    pub message: String,
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(file) = &self.file {
            write!(f, "{}", file.display())?;
            if let Some(pos) = self.pos {
                write!(f, ":{pos}")?;
            }
            f.write_str(": ")?;
        } else if let Some(pos) = self.pos {
            write!(f, "{pos}: ")?;
        }
        write!(f, "{}[{}]: ", self.severity, self.code.as_str())?;
        if let Some(path) = &self.path {
            write!(f, "{path}: ")?;
        }
        f.write_str(&self.message)
    }
}

/// A field that no parser consumed (`.darkest` field or JSON key).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownField {
    /// Where it was seen, for example `hero.combat_skill` or `effect`.
    pub scope: &'static str,
    /// The field name without the leading dot.
    pub name: String,
    /// Position in `.darkest` text, when known.
    pub pos: Option<Position>,
    /// JSON path, when known.
    pub path: Option<String>,
    /// File, filled in when absorbed by a loader.
    pub file: Option<PathBuf>,
}

/// A record kind (the `name:` header) that no parser models.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownRecord {
    /// Which file kind it was seen in, for example `hero` or `monster`.
    pub scope: &'static str,
    /// The record header without the colon.
    pub name: String,
    /// Position of the header.
    pub pos: Option<Position>,
    /// File, filled in when absorbed by a loader.
    pub file: Option<PathBuf>,
}

/// Everything a parser reports besides the data itself.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Diagnostics {
    /// Problems found.
    pub issues: Vec<Issue>,
    /// Fields that were kept but not understood.
    pub unknown_fields: Vec<UnknownField>,
    /// Records that were kept but not understood.
    pub unknown_records: Vec<UnknownRecord>,
}

impl Diagnostics {
    /// An empty set.
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn issue(
        &mut self,
        severity: Severity,
        code: IssueCode,
        pos: Option<Position>,
        message: impl Into<String>,
    ) {
        self.issues.push(Issue {
            severity,
            code,
            file: None,
            pos,
            path: None,
            message: message.into(),
        });
    }

    pub(crate) fn error(&mut self, code: IssueCode, pos: Option<Position>, msg: impl Into<String>) {
        self.issue(Severity::Error, code, pos, msg);
    }

    pub(crate) fn warn(&mut self, code: IssueCode, pos: Option<Position>, msg: impl Into<String>) {
        self.issue(Severity::Warning, code, pos, msg);
    }

    pub(crate) fn json_issue(
        &mut self,
        severity: Severity,
        code: IssueCode,
        path: &str,
        message: impl Into<String>,
    ) {
        self.issues.push(Issue {
            severity,
            code,
            file: None,
            pos: None,
            path: Some(path.to_owned()),
            message: message.into(),
        });
    }

    /// Number of [`Severity::Error`] issues.
    pub fn error_count(&self) -> usize {
        self.issues
            .iter()
            .filter(|i| i.severity == Severity::Error)
            .count()
    }

    /// True when no issue of [`Severity::Error`] was recorded.
    pub fn is_clean(&self) -> bool {
        self.error_count() == 0
    }

    /// Tags every item that has no file yet with `file`.
    pub(crate) fn set_file(&mut self, file: &Path) {
        for i in &mut self.issues {
            i.file.get_or_insert_with(|| file.to_path_buf());
        }
        for u in &mut self.unknown_fields {
            u.file.get_or_insert_with(|| file.to_path_buf());
        }
        for u in &mut self.unknown_records {
            u.file.get_or_insert_with(|| file.to_path_buf());
        }
    }
}

/// Kinds of data file the loader recognises.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileKind {
    /// `heroes/<class>/<class>.info.darkest`
    Hero,
    /// `monsters/<family>/<variant>/<variant>.info.darkest`
    Monster,
    /// `*.effects.darkest`
    Effects,
    /// `*.buffs.json`
    Buffs,
    /// `*quirk_library.json`
    Quirks,
    /// `*trait_library.json`
    Traits,
    /// `*.monster_brains.json`
    Brains,
    /// `shared/rules.json`
    Rules,
    /// `trinkets/*.json`
    Trinkets,
}

impl FileKind {
    /// Stable short name.
    pub fn as_str(self) -> &'static str {
        match self {
            FileKind::Hero => "hero",
            FileKind::Monster => "monster",
            FileKind::Effects => "effects",
            FileKind::Buffs => "buffs",
            FileKind::Quirks => "quirks",
            FileKind::Traits => "traits",
            FileKind::Brains => "brains",
            FileKind::Rules => "rules",
            FileKind::Trinkets => "trinkets",
        }
    }
}

/// Aggregated statistics for one unknown field name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownStat {
    /// How many times it was seen.
    pub count: usize,
    /// First place it was seen.
    pub example: UnknownField,
}

/// Result of loading a whole install: counts, issues and unknown fields.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LoadReport {
    /// Files successfully opened and parsed, by kind.
    pub files: BTreeMap<FileKind, usize>,
    /// Every issue found, in discovery order (files sorted by path).
    pub issues: Vec<Issue>,
    /// Unknown fields keyed by `(scope, name)`.
    pub unknown_fields: BTreeMap<(String, String), UnknownStat>,
    /// Unknown record headers keyed by `(scope, name)`.
    pub unknown_records: BTreeMap<(String, String), UnknownStat>,
}

impl LoadReport {
    /// Merges one file's diagnostics into the report.
    pub(crate) fn absorb(&mut self, mut d: Diagnostics, file: &Path) {
        d.set_file(file);
        self.issues.append(&mut d.issues);
        for u in d.unknown_fields {
            let key = (u.scope.to_owned(), u.name.clone());
            self.unknown_fields
                .entry(key)
                .and_modify(|s| s.count += 1)
                .or_insert(UnknownStat {
                    count: 1,
                    example: u,
                });
        }
        for u in d.unknown_records {
            let key = (u.scope.to_owned(), u.name.clone());
            let ex = UnknownField {
                scope: u.scope,
                name: u.name,
                pos: u.pos,
                path: None,
                file: u.file,
            };
            self.unknown_records
                .entry(key)
                .and_modify(|s| s.count += 1)
                .or_insert(UnknownStat {
                    count: 1,
                    example: ex,
                });
        }
    }

    /// Number of [`Severity::Error`] issues.
    pub fn error_count(&self) -> usize {
        self.issues
            .iter()
            .filter(|i| i.severity == Severity::Error)
            .count()
    }

    /// Number of [`Severity::Warning`] issues.
    pub fn warning_count(&self) -> usize {
        self.issues.len() - self.error_count()
    }

    /// Total number of files parsed.
    pub fn total_files(&self) -> usize {
        self.files.values().sum()
    }
}

/// Failures that stop a load completely.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The install directory cannot be read.
    #[error("cannot read install directory {}: {source}", path.display())]
    BadRoot {
        /// The directory that was given.
        path: PathBuf,
        /// Underlying I/O error.
        source: std::io::Error,
    },
    /// The directory exists but holds none of the expected data files.
    #[error(
        "no Darkest Dungeon data files found under {}; expected heroes/, monsters/, effects/ or shared/",
        .0.display()
    )]
    NoData(PathBuf),
    /// Strict mode: at least one error-level issue was found.
    #[error("strict mode: {count} error(s); first: {first}")]
    Strict {
        /// Number of error-level issues.
        count: usize,
        /// The first one.
        first: Box<Issue>,
    },
}
