//! Out-of-combat data: curios, traps and obstacles, dungeons (mash/props),
//! campaign (quest/town), loot, upgrades and inventory (supplies).
//!
//! [`load_out_of_combat`] reads the directories the main loader skips
//! (`curios`, `dungeons`, `campaign`, `loot`, `upgrades`, `inventory`, also
//! under `dlc/<name>/`) into generic tables. Their exact schemas have not been
//! measured on an install (see `docs/research/outofcombat-formats.md`), so
//! this loader makes no per-field assumptions [unverified]:
//!
//! - `*.json`: every top-level key whose value is an array becomes a table;
//!   every object in it becomes an [`OocRecord`] with all keys kept
//!   verbatim. Non-array top-level values are kept in [`OocFile::scalars`].
//! - `*.darkest`: every `header: .key value ...` record becomes an
//!   [`OocRecord`] in the table named after its header; values are kept as
//!   raw token text.
//! - A record's id is the first present string among `id`, `name`, `code`
//!   (or the first token of that field in `.darkest`); the key used is kept
//!   in [`OocRecord::id_key`]. A record with none is **unresolved**: it is
//!   kept with its index and fields, never given a made-up id.
//! - `*.csv` (**guess**: the install holds 16 `.csv` files whose directory is
//!   not recorded; see `docs/research/install-data-economy-schema.md`): the
//!   first non-empty line is the header, the delimiter is the most frequent of
//!   `,` `;` tab in it, `"` quotes with `""` as an escaped quote, and each row
//!   becomes an [`OocRecord`] in one table named `rows` whose fields are the
//!   header names (trimmed) with the cell text as a JSON string. A row whose
//!   cell count differs from the header's is kept with
//!   [`OocRecord::problem`] set.
//! - Files that cannot be read or have an unsupported extension are listed in
//!   [`OutOfCombat::unreadable`], never silently dropped.
//!
//! Read-only (CLAUDE.md rule 1); no game file is committed (tests use
//! synthetic text).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value as Json;

use crate::darkest::lex;
use crate::diag::{Diagnostics, IssueCode, LoadReport};
use crate::json::JsonMap;
use crate::loader::read_text;

/// Which kind of out-of-combat data a file holds (by directory; a file name
/// containing `trap` or `obstacle` is [`OocDomain::Traps`] wherever it is).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OocDomain {
    /// `curios/**`
    Curios,
    /// Trap and obstacle files.
    Traps,
    /// `dungeons/**` (mash and props files).
    Dungeons,
    /// `campaign/**` (quest and town files).
    Campaign,
    /// `loot/**`
    Loot,
    /// `upgrades/**`
    Upgrades,
    /// `inventory/**` (supplies and items).
    Inventory,
}

impl OocDomain {
    /// Stable short name.
    pub fn as_str(self) -> &'static str {
        match self {
            OocDomain::Curios => "curios",
            OocDomain::Traps => "traps",
            OocDomain::Dungeons => "dungeons",
            OocDomain::Campaign => "campaign",
            OocDomain::Loot => "loot",
            OocDomain::Upgrades => "upgrades",
            OocDomain::Inventory => "inventory",
        }
    }

    fn from_dir(name: &str) -> Option<Self> {
        match name {
            "curios" => Some(OocDomain::Curios),
            "dungeons" => Some(OocDomain::Dungeons),
            "campaign" => Some(OocDomain::Campaign),
            "loot" => Some(OocDomain::Loot),
            "upgrades" => Some(OocDomain::Upgrades),
            "inventory" => Some(OocDomain::Inventory),
            _ => None,
        }
    }
}

const DOMAIN_DIRS: &[&str] = &[
    "curios",
    "dungeons",
    "campaign",
    "loot",
    "upgrades",
    "inventory",
];
const ID_KEYS: &[&str] = &["id", "name", "code"];
const MAX_DEPTH: usize = 12;

/// One object (JSON) or record (`.darkest`) of a table.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OocRecord {
    /// Position in its table.
    pub index: usize,
    /// The id, if one of `id`, `name`, `code` was present as a string.
    pub id: Option<String>,
    /// Which key supplied [`OocRecord::id`].
    pub id_key: Option<&'static str>,
    /// All fields verbatim (`.darkest` values are arrays of token text).
    pub fields: JsonMap,
    /// Why the record is not a normal object/record, if so (for example a
    /// JSON array element that is not an object, kept as `fields["value"]`).
    pub problem: Option<String>,
}

impl OocRecord {
    /// True if the record has an id and no problem.
    pub fn is_resolved(&self) -> bool {
        self.id.is_some() && self.problem.is_none()
    }
}

/// An array of records under one JSON key, or all records of one header.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OocTable {
    /// JSON key (`""` for a top-level array) or `.darkest` header.
    pub key: String,
    /// Records in file order.
    pub records: Vec<OocRecord>,
}

/// One data file.
#[derive(Debug, Clone, PartialEq)]
pub struct OocFile {
    /// Path relative to the install root.
    pub rel: PathBuf,
    /// Domain.
    pub domain: OocDomain,
    /// Tables in key/header order of first appearance.
    pub tables: Vec<OocTable>,
    /// JSON top-level keys that are not arrays of records.
    pub scalars: JsonMap,
}

/// A file that was found but not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnreadableFile {
    /// Path relative to the install root.
    pub rel: PathBuf,
    /// Domain by directory.
    pub domain: OocDomain,
    /// Why (unsupported extension, binary, parse error, I/O).
    pub reason: String,
}

/// Everything loaded by [`load_out_of_combat`].
#[derive(Debug, Clone, Default)]
pub struct OutOfCombat {
    /// Readable files, base game first, then `dlc/`, each sorted by path.
    pub files: Vec<OocFile>,
    /// Files not read, with the reason.
    pub unreadable: Vec<UnreadableFile>,
    /// Issues found while parsing.
    pub report: LoadReport,
}

/// Per-domain counts, see [`OutOfCombat::counts`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OocCounts {
    /// Readable files.
    pub files: usize,
    /// Records with an id and no problem.
    pub resolved: usize,
    /// Records kept without an id or with a problem.
    pub unresolved: usize,
    /// Files not read.
    pub unreadable: usize,
}

impl OutOfCombat {
    /// Counts per domain.
    pub fn counts(&self) -> BTreeMap<OocDomain, OocCounts> {
        let mut out: BTreeMap<OocDomain, OocCounts> = BTreeMap::new();
        for f in &self.files {
            let c = out.entry(f.domain).or_default();
            c.files += 1;
            for r in f.tables.iter().flat_map(|t| &t.records) {
                if r.is_resolved() {
                    c.resolved += 1;
                } else {
                    c.unresolved += 1;
                }
            }
        }
        for u in &self.unreadable {
            out.entry(u.domain).or_default().unreadable += 1;
        }
        out
    }

    /// First record with this id in `domain` (base game wins over DLC).
    pub fn find(&self, domain: OocDomain, id: &str) -> Option<&OocRecord> {
        self.files
            .iter()
            .filter(|f| f.domain == domain)
            .flat_map(|f| &f.tables)
            .flat_map(|t| &t.records)
            .find(|r| r.id.as_deref() == Some(id))
    }
}

/// Reads the out-of-combat directories of an install, read-only.
/// A missing directory is simply absent (no error); an unreadable file or
/// directory is listed in [`OutOfCombat::unreadable`] or the report.
pub fn load_out_of_combat(root: impl AsRef<Path>) -> OutOfCombat {
    let root = root.as_ref();
    let mut found: Vec<(PathBuf, OocDomain)> = Vec::new();
    let mut walk_diag = Diagnostics::new();
    let mut bases: Vec<PathBuf> = vec![PathBuf::new()];
    let dlc = root.join("dlc");
    if let Ok(rd) = fs::read_dir(&dlc) {
        let mut names: Vec<String> = rd
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        bases.extend(names.into_iter().map(|n| Path::new("dlc").join(n)));
    }
    for base in &bases {
        let Ok(rd) = fs::read_dir(root.join(base)) else {
            continue;
        };
        let mut dirs: Vec<(String, String)> = rd
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                (n.to_ascii_lowercase(), n)
            })
            .filter(|(l, _)| DOMAIN_DIRS.contains(&l.as_str()))
            .collect();
        dirs.sort();
        for (lower, real) in dirs {
            let Some(domain) = OocDomain::from_dir(&lower) else {
                continue;
            };
            walk(
                root,
                &base.join(real),
                domain,
                0,
                &mut found,
                &mut walk_diag,
            );
        }
    }

    let mut out = OutOfCombat::default();
    out.report.absorb(walk_diag, Path::new(""));
    for (rel, base_domain) in found {
        let name = rel
            .file_name()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let domain = if name.contains("trap") || name.contains("obstacle") {
            OocDomain::Traps
        } else {
            base_domain
        };
        let mut diag = Diagnostics::new();
        let parsed = if name.ends_with(".json") {
            read_text(&root.join(&rel), &mut diag).map(|t| parse_json_file(&t, &mut diag))
        } else if name.ends_with(".darkest") {
            read_text(&root.join(&rel), &mut diag).map(|t| parse_darkest_file(&t, &mut diag))
        } else if name.ends_with(".csv") {
            read_text(&root.join(&rel), &mut diag).map(|t| parse_csv_file(&t, &mut diag))
        } else {
            out.unreadable.push(UnreadableFile {
                rel,
                domain,
                reason: "unsupported file extension (only .json, .darkest and .csv are read)"
                    .into(),
            });
            continue;
        };
        match parsed {
            Some(Some((tables, scalars))) => out.files.push(OocFile {
                rel: rel.clone(),
                domain,
                tables,
                scalars,
            }),
            Some(None) | None => {
                let reason = diag
                    .issues
                    .iter()
                    .find(|i| i.severity == crate::diag::Severity::Error)
                    .or(diag.issues.first())
                    .map(|i| i.message.clone())
                    .unwrap_or_else(|| "file could not be read".into());
                out.unreadable.push(UnreadableFile {
                    rel: rel.clone(),
                    domain,
                    reason,
                });
            }
        }
        out.report.absorb(diag, &rel);
    }
    out
}

fn walk(
    root: &Path,
    rel: &Path,
    domain: OocDomain,
    depth: usize,
    out: &mut Vec<(PathBuf, OocDomain)>,
    diag: &mut Diagnostics,
) {
    if depth > MAX_DEPTH {
        return;
    }
    let rd = match fs::read_dir(root.join(rel)) {
        Ok(rd) => rd,
        Err(e) => {
            diag.error(
                IssueCode::Io,
                None,
                format!("cannot list {}: {e}", rel.display()),
            );
            return;
        }
    };
    let mut names: Vec<(String, bool)> = Vec::new();
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() || ft.is_file() {
            names.push((e.file_name().to_string_lossy().into_owned(), ft.is_dir()));
        }
    }
    names.sort();
    for (name, is_dir) in names {
        let child = rel.join(&name);
        if is_dir {
            walk(root, &child, domain, depth + 1, out, diag);
        } else {
            out.push((child, domain));
        }
    }
}

type Parsed = (Vec<OocTable>, JsonMap);

fn json_to_record(index: usize, item: &Json) -> OocRecord {
    match item {
        Json::Object(m) => {
            let mut r = OocRecord {
                index,
                fields: m.clone(),
                ..OocRecord::default()
            };
            for k in ID_KEYS {
                if let Some(Json::String(s)) = m.get(*k) {
                    r.id = Some(s.clone());
                    r.id_key = Some(k);
                    break;
                }
            }
            r
        }
        other => {
            let mut fields = JsonMap::new();
            fields.insert("value".into(), other.clone());
            OocRecord {
                index,
                fields,
                problem: Some("array element is not an object".into()),
                ..OocRecord::default()
            }
        }
    }
}

fn parse_json_file(text: &str, diag: &mut Diagnostics) -> Option<Parsed> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let root: Json = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => {
            diag.error(
                IssueCode::JsonSyntax,
                Some(crate::diag::Position {
                    line: (e.line() as u32).max(1),
                    column: (e.column() as u32).max(1),
                }),
                e.to_string(),
            );
            return None;
        }
    };
    let table = |key: &str, items: &[Json]| OocTable {
        key: key.to_owned(),
        records: items
            .iter()
            .enumerate()
            .map(|(i, v)| json_to_record(i, v))
            .collect(),
    };
    match root {
        Json::Array(items) => Some((vec![table("", &items)], JsonMap::new())),
        Json::Object(m) => {
            let mut tables = Vec::new();
            let mut scalars = JsonMap::new();
            for (k, v) in m {
                match v {
                    Json::Array(items) => tables.push(table(&k, &items)),
                    other => {
                        scalars.insert(k, other);
                    }
                }
            }
            Some((tables, scalars))
        }
        _ => {
            diag.json_issue(
                crate::diag::Severity::Error,
                IssueCode::JsonShape,
                "$",
                "expected a JSON object or array at the top level".to_owned(),
            );
            None
        }
    }
}

/// Splits CSV text into rows of cells. Quoted cells may hold the delimiter,
/// line breaks and `""`. Returns `None` for an unterminated quote.
fn csv_rows(text: &str, delim: char) -> Option<Vec<Vec<String>>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut cell_started = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cell.push('"');
                } else {
                    quoted = false;
                }
            } else {
                cell.push(c);
            }
            continue;
        }
        match c {
            '"' if !cell_started => {
                quoted = true;
                cell_started = true;
            }
            c if c == delim => {
                row.push(std::mem::take(&mut cell));
                cell_started = false;
            }
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut cell));
                cell_started = false;
                rows.push(std::mem::take(&mut row));
            }
            c => {
                cell.push(c);
                cell_started = true;
            }
        }
    }
    if quoted {
        return None;
    }
    if cell_started || !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    Some(rows)
}

fn parse_csv_file(text: &str, diag: &mut Diagnostics) -> Option<Parsed> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let header_line = text.lines().find(|l| !l.trim().is_empty())?;
    let delim = [',', ';', '\t']
        .into_iter()
        .max_by_key(|d| header_line.matches(*d).count())
        .filter(|d| header_line.contains(*d))
        .unwrap_or(',');
    let Some(rows) = csv_rows(text, delim) else {
        diag.error(
            IssueCode::UnterminatedString,
            None,
            "a quoted CSV cell is not closed".to_owned(),
        );
        return None;
    };
    let mut rows = rows
        .into_iter()
        .filter(|r| !(r.len() == 1 && r[0].trim().is_empty()));
    let header: Vec<String> = rows.next()?.iter().map(|h| h.trim().to_owned()).collect();
    let mut table = OocTable {
        key: "rows".to_owned(),
        records: Vec::new(),
    };
    for (index, cells) in rows.enumerate() {
        let mut fields = JsonMap::new();
        for (h, c) in header.iter().zip(&cells) {
            if !h.is_empty() {
                fields.insert(h.clone(), Json::String(c.trim().to_owned()));
            }
        }
        let mut r = OocRecord {
            index,
            fields,
            problem: (cells.len() != header.len()).then(|| {
                format!(
                    "row has {} cells, the header has {}",
                    cells.len(),
                    header.len()
                )
            }),
            ..OocRecord::default()
        };
        for k in ID_KEYS {
            if let Some(Json::String(v)) = r.fields.get(*k)
                && !v.is_empty()
            {
                r.id = Some(v.clone());
                r.id_key = Some(k);
                break;
            }
        }
        table.records.push(r);
    }
    Some((vec![table], JsonMap::new()))
}

fn parse_darkest_file(text: &str, diag: &mut Diagnostics) -> Option<Parsed> {
    let raw = lex(text, diag);
    let mut tables: Vec<OocTable> = Vec::new();
    for rec in raw {
        let mut fields = JsonMap::new();
        for f in &rec.fields {
            let vals = f
                .tokens
                .iter()
                .map(|t| Json::String(t.text.clone()))
                .collect();
            fields.insert(f.name.clone(), Json::Array(vals));
        }
        let mut r = OocRecord {
            fields,
            ..OocRecord::default()
        };
        for k in ID_KEYS {
            if let Some(Json::Array(a)) = r.fields.get(*k)
                && let Some(Json::String(s)) = a.first()
            {
                r.id = Some(s.clone());
                r.id_key = Some(k);
                break;
            }
        }
        let idx = match tables.iter().position(|t| t.key == rec.name) {
            Some(i) => i,
            None => {
                tables.push(OocTable {
                    key: rec.name.clone(),
                    records: Vec::new(),
                });
                tables.len() - 1
            }
        };
        r.index = tables[idx].records.len();
        tables[idx].records.push(r);
    }
    Some((tables, JsonMap::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("dd-ooc-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn put(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    #[test]
    fn json_tables_scalars_and_unresolved() {
        let mut d = Diagnostics::new();
        let (tables, scalars) = parse_json_file(
            r#"{"version":2,"props":[{"id":"syn_crate","x":1},{"name":"by_name"},{"x":2},7]}"#,
            &mut d,
        )
        .unwrap();
        assert_eq!(scalars.len(), 1);
        let r = &tables[0].records;
        assert_eq!(r[0].id.as_deref(), Some("syn_crate"));
        assert_eq!(r[0].id_key, Some("id"));
        assert_eq!(r[1].id_key, Some("name"));
        assert!(r[2].id.is_none() && !r[2].is_resolved());
        assert_eq!(r[2].index, 2);
        assert!(r[3].problem.is_some() && r[3].id.is_none());
    }

    #[test]
    fn darkest_records_group_by_header() {
        let mut d = Diagnostics::new();
        let (tables, _) = parse_darkest_file(
            "room: .id \"r1\" .doors 2 3\nroom: .doors 1\nspawn: .code \"c\"\n",
            &mut d,
        )
        .unwrap();
        assert_eq!(tables.len(), 2);
        assert_eq!(tables[0].key, "room");
        assert_eq!(tables[0].records.len(), 2);
        assert_eq!(tables[0].records[0].id.as_deref(), Some("r1"));
        assert!(tables[0].records[1].id.is_none());
        assert_eq!(tables[1].records[0].id_key, Some("code"));
    }

    #[test]
    fn loads_domains_dlc_and_records_unreadable() {
        let root = tmp("load");
        put(
            &root,
            "curios/syn.curios.json",
            r#"{"curios":[{"id":"a"}]}"#,
        );
        put(
            &root,
            "dungeons/syn/syn.1.mash.darkest",
            "room: .id \"x\"\n",
        );
        put(
            &root,
            "campaign/quest/q.json",
            r#"{"quests":[{"id":"q1"}]}"#,
        );
        put(
            &root,
            "campaign/town/syn_trap_events.json",
            r#"[{"id":"t"}]"#,
        );
        put(&root, "loot/l.json", "{ broken");
        put(&root, "upgrades/u.xml", "<a/>");
        put(
            &root,
            "inventory/i.json",
            r#"{"items":[{"id":"torch"},{}]}"#,
        );
        put(
            &root,
            "dlc/9_x/curios/c.json",
            r#"{"curios":[{"id":"a"},{"id":"b"}]}"#,
        );
        put(&root, "heroes/h/h.info.darkest", "ignored: .id \"z\"\n");
        let o = load_out_of_combat(&root);
        let c = o.counts();
        assert_eq!(c[&OocDomain::Curios].resolved, 3);
        assert_eq!(c[&OocDomain::Traps].resolved, 1);
        assert_eq!(c[&OocDomain::Dungeons].resolved, 1);
        assert_eq!(c[&OocDomain::Campaign].resolved, 1);
        assert_eq!(c[&OocDomain::Inventory].unresolved, 1);
        assert_eq!(c[&OocDomain::Loot].unreadable, 1);
        assert_eq!(c[&OocDomain::Upgrades].unreadable, 1);
        assert!(o.files.iter().all(|f| !f.rel.starts_with("heroes")));
        // Base game first; duplicate id `a` resolves to the base copy.
        assert!(o.find(OocDomain::Curios, "a").is_some());
        assert!(o.find(OocDomain::Curios, "zzz").is_none());
        assert!(o.report.error_count() >= 1);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn csv_header_delimiter_quotes_and_ragged_rows() {
        let mut d = Diagnostics::new();
        let (tables, _) = parse_csv_file(
            "\u{feff}id;Result Type;chance\r\nsyn_a;\"loot; big\";25%\r\n\r\nsyn_b;x\nsyn_c;\"say \"\"hi\"\"\";1\n",
            &mut d,
        )
        .unwrap();
        let r = &tables[0].records;
        assert_eq!(tables[0].key, "rows");
        assert_eq!(r.len(), 3, "the blank line is skipped");
        assert_eq!(r[0].id.as_deref(), Some("syn_a"));
        assert_eq!(r[0].fields["Result Type"], "loot; big");
        assert_eq!(r[0].fields["chance"], "25%");
        assert!(r[0].problem.is_none());
        assert!(r[1].problem.as_deref().unwrap().contains("2 cells"));
        assert_eq!(r[1].fields["id"], "syn_b");
        assert_eq!(r[2].fields["Result Type"], "say \"hi\"");
    }

    #[test]
    fn csv_tab_and_comma_delimiters_and_garbage() {
        let mut d = Diagnostics::new();
        let (t, _) = parse_csv_file("name\tprice\nx\t5\n", &mut d).unwrap();
        assert_eq!(t[0].records[0].id_key, Some("name"));
        let (t, _) = parse_csv_file("a,b\n1,2", &mut d).unwrap();
        assert_eq!(t[0].records[0].fields["b"], "2");
        // Header only: a readable file with no rows. Empty: not a table.
        assert!(
            parse_csv_file("a,b\n", &mut d).unwrap().0[0]
                .records
                .is_empty()
        );
        assert!(parse_csv_file("\n\n", &mut d).is_none());
        // Unterminated quote is an error, not a panic or a guessed row.
        let mut d = Diagnostics::new();
        assert!(parse_csv_file("a,b\n\"x,2\n", &mut d).is_none());
        assert_eq!(d.issues.len(), 1);
    }

    #[test]
    fn missing_dirs_and_bad_shapes_do_not_panic() {
        let root = tmp("empty");
        assert!(load_out_of_combat(&root).files.is_empty());
        put(&root, "loot/a.json", "3");
        put(&root, "loot/b.json", "");
        let o = load_out_of_combat(&root);
        assert_eq!(o.unreadable.len(), 2);
        fs::remove_dir_all(&root).unwrap();
    }
}
