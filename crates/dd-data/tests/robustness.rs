//! Property/fuzz-style tests: malformed input must never panic, issue
//! positions must stay inside the text, and parsing must be deterministic.
//!
//! No external fuzzing crate: a small xorshift generator keeps the runs
//! reproducible (fixed seeds) and the dependency list short.

use std::fs;
use std::path::{Path, PathBuf};

use dd_data::brains::parse_brains;
use dd_data::buffs::parse_buffs;
use dd_data::darkest::lex;
use dd_data::effects::parse_effects;
use dd_data::hero::parse_hero;
use dd_data::monster::parse_monster;
use dd_data::quirks::parse_quirks;
use dd_data::rules::parse_rules;
use dd_data::traits::parse_traits;
use dd_data::{Diagnostics, IssueCode, Percent, RankSet, TargetSpec, load_dir};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn fixture(rel: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/install_min")
        .join(rel);
    fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

const SNIPPETS: &[&str] = &[
    "\"",
    ".",
    ":",
    "@",
    "~",
    "?",
    "%",
    "\n",
    "\r\n",
    "\0",
    "é",
    "\u{feff}",
    "{",
    "}",
    "[",
    "]",
    ",",
    " ",
    "\t",
    ".id",
    ".level",
    "9999999999999999999999",
    "-",
    "1e999",
    "nan",
    "\\",
    "//",
    "#",
    "combat_skill:",
    "null",
    "true",
    "\"\"",
    "\u{1F600}",
    "\u{200B}",
    ".a.b.c",
    "::",
];

/// Applies a few random edits on character boundaries.
fn mutate(rng: &mut Rng, text: &str) -> String {
    let mut chars: Vec<char> = text.chars().collect();
    for _ in 0..1 + rng.below(6) {
        if chars.is_empty() {
            chars.extend("x".chars());
        }
        let at = rng.below(chars.len());
        match rng.below(6) {
            0 => {
                let end = (at + 1 + rng.below(40)).min(chars.len());
                chars.drain(at..end);
            }
            1 => {
                let end = (at + 1 + rng.below(80)).min(chars.len());
                let dup: Vec<char> = chars[at..end].to_vec();
                let to = rng.below(chars.len());
                for (i, c) in dup.into_iter().enumerate() {
                    chars.insert(to + i, c);
                }
            }
            2 | 3 => {
                let s = SNIPPETS[rng.below(SNIPPETS.len())];
                for (i, c) in s.chars().enumerate() {
                    chars.insert(at + i, c);
                }
            }
            4 => chars.truncate(at),
            _ => {
                chars[at] = SNIPPETS[rng.below(SNIPPETS.len())]
                    .chars()
                    .next()
                    .unwrap_or('x')
            }
        }
    }
    chars.into_iter().collect()
}

fn check_positions(d: &Diagnostics, text: &str) {
    let lines = text.split('\n').count() as u32;
    for i in &d.issues {
        if let Some(p) = i.pos {
            assert!(
                p.line >= 1 && p.line <= lines,
                "line {} of {lines}: {i}",
                p.line
            );
            assert!(p.column >= 1, "{i}");
            if i.code != IssueCode::JsonSyntax {
                let line = text.split('\n').nth(p.line as usize - 1).unwrap();
                let width = line.chars().count() as u32;
                assert!(
                    p.column <= width.max(1),
                    "column {} past line of {width}: {i}",
                    p.column
                );
            }
        }
    }
    for u in &d.unknown_fields {
        if let Some(p) = u.pos {
            assert!(p.line >= 1 && p.line <= lines);
        }
    }
}

fn run_text_parsers(text: &str) {
    let mut d = Diagnostics::new();
    let _ = parse_hero("h", text, &mut d);
    check_positions(&d, text);
    let mut d = Diagnostics::new();
    let m = parse_monster("m", text, &mut d);
    check_positions(&d, text);
    let mut d2 = Diagnostics::new();
    let m2 = parse_monster("m", text, &mut d2);
    assert_eq!(m, m2, "parsing must be deterministic");
    assert_eq!(d, d2);
    let mut d = Diagnostics::new();
    let _ = parse_effects(text, &mut d);
    check_positions(&d, text);
    let mut d = Diagnostics::new();
    let _ = lex(text, &mut d);
    check_positions(&d, text);
}

fn run_json_parsers(text: &str) {
    for f in [
        |t: &str, d: &mut Diagnostics| drop(parse_buffs(t, d)),
        |t: &str, d: &mut Diagnostics| drop(parse_quirks(t, d)),
        |t: &str, d: &mut Diagnostics| drop(parse_traits(t, d)),
        |t: &str, d: &mut Diagnostics| drop(parse_brains(t, d)),
        |t: &str, d: &mut Diagnostics| drop(parse_rules(t, d)),
    ] {
        let mut d = Diagnostics::new();
        f(text, &mut d);
        check_positions(&d, text);
    }
}

#[test]
fn mutated_darkest_files_never_panic() {
    let seeds = [
        fixture("heroes/test_knight/test_knight.info.darkest"),
        fixture("heroes/test_mage/test_mage.info.darkest"),
        fixture("monsters/test_boss/test_boss_A/test_boss_A.info.darkest"),
        fixture("monsters/test_bone/test_bone_A/test_bone_A.info.darkest"),
        fixture("effects/base.effects.darkest"),
    ];
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for seed in &seeds {
        run_text_parsers(seed);
        for _ in 0..1500 {
            run_text_parsers(&mutate(&mut rng, seed));
        }
    }
}

#[test]
fn mutated_json_files_never_panic() {
    let seeds = [
        fixture("shared/buffs/base.buffs.json"),
        fixture("shared/quirk/quirk_library.json"),
        fixture("shared/trait/trait_library.json"),
        fixture("raid/ai/base.monster_brains.json"),
        fixture("shared/rules.json"),
    ];
    let mut rng = Rng(0x0123_4567_89AB_CDEF);
    for seed in &seeds {
        run_json_parsers(seed);
        for _ in 0..1500 {
            run_json_parsers(&mutate(&mut rng, seed));
        }
    }
}

#[test]
fn random_token_soup_never_panics() {
    let words = [
        "combat_skill:",
        "effect:",
        "stats:",
        "skill:",
        ".id",
        ".level",
        ".atk",
        ".dmg",
        ".launch",
        ".target",
        ".move",
        ".heal",
        ".effect",
        ".crit",
        ".name",
        ".target",
        "\"x\"",
        "\"\"",
        "12%",
        "-5%",
        "4321",
        "~@12",
        "?",
        "@",
        "3",
        "-1",
        "true",
        "False",
        "word",
        "0.40",
        "\n",
        "\r\n",
        "  ",
        "\"unclosed",
        "é",
        ".",
        ":",
        "1e9%",
    ];
    let mut rng = Rng(0xDEAD_BEEF_CAFE_F00D);
    for _ in 0..4000 {
        let n = rng.below(60);
        let mut s = String::new();
        for _ in 0..n {
            s.push_str(words[rng.below(words.len())]);
            if rng.below(4) != 0 {
                s.push(' ');
            }
        }
        run_text_parsers(&s);
    }
}

#[test]
fn degenerate_inputs() {
    let long_line = format!("a: .x {}", "1 ".repeat(100_000));
    let long_string = format!("a: .x \"{}", "y".repeat(200_000));
    let deep_json = format!("{}{}", "[".repeat(10_000), "]".repeat(10_000));
    let many_fields = format!("a: {}", ".f 1 ".repeat(50_000));
    for text in [
        "",
        "\n\n\n",
        "\r",
        "\0",
        "\u{feff}",
        ":",
        "a:",
        ".",
        "\"",
        long_line.as_str(),
        long_string.as_str(),
        many_fields.as_str(),
    ] {
        run_text_parsers(text);
    }
    for text in [
        "",
        "{",
        "}",
        "null",
        "\"s\"",
        "0",
        deep_json.as_str(),
        "{\"buffs\":",
        "{\"buffs\":[{}]}",
    ] {
        run_json_parsers(text);
    }
}

#[test]
fn value_parsers_on_random_strings() {
    let alphabet: Vec<char> = "0123456789.%-+@~?eEnNaAiIfF x\u{e9}\u{1F600}"
        .chars()
        .collect();
    let mut rng = Rng(42);
    for _ in 0..20_000 {
        let n = rng.below(12);
        let s: String = (0..n)
            .map(|_| alphabet[rng.below(alphabet.len())])
            .collect();
        if let Some(p) = Percent::parse(&s) {
            assert!(p.points().is_finite() && s.ends_with('%'), "{s:?}");
        }
        if let Ok(r) = RankSet::from_digits(&s) {
            assert!(r.len() <= 4);
            assert!(s.chars().all(|c| ('1'..='4').contains(&c)));
        }
        if let Ok(t) = TargetSpec::parse(&s) {
            assert!(t.ranks.len() <= 4);
        }
    }
}

fn temp_tree(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dd-data-fuzz-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(root: &Path, rel: &str, bytes: &[u8]) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, bytes).unwrap();
}

#[test]
fn loader_survives_garbage_files() {
    let root = temp_tree("garbage");
    let mut rng = Rng(7);
    let rels = [
        "heroes/a/a.info.darkest",
        "monsters/f/f_A/f_A.info.darkest",
        "effects/x.effects.darkest",
        "shared/buffs/b.buffs.json",
        "shared/quirk/quirk_library.json",
        "shared/trait/trait_library.json",
        "raid/ai/x.monster_brains.json",
        "shared/rules.json",
    ];
    for round in 0..40 {
        for rel in rels {
            let len = rng.below(400);
            let bytes: Vec<u8> = (0..len)
                .map(|_| match rng.below(5) {
                    0 => b'"',
                    1 => b'.',
                    2 => b"{}[]:,"[rng.below(6)],
                    3 => rng.below(256) as u8,
                    _ => b'a' + rng.below(26) as u8,
                })
                .collect();
            write(&root, rel, &bytes);
        }
        // Whatever is in the files, loading either succeeds or returns an error value.
        let _ = load_dir(&root);
        let _ = round;
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn loader_handles_encodings_and_oversized_nesting() {
    let root = temp_tree("enc");
    // UTF-8 with BOM and CRLF, UTF-16 with BOM, invalid UTF-8, binary.
    write(
        &root,
        "heroes/bom/bom.info.darkest",
        b"\xEF\xBB\xBFresistances: .stun 10%\r\n",
    );
    let utf16: Vec<u8> = [0xFFu8, 0xFE]
        .into_iter()
        .chain(
            "resistances: .stun 20%\n"
                .encode_utf16()
                .flat_map(u16::to_le_bytes),
        )
        .collect();
    write(&root, "heroes/u16/u16.info.darkest", &utf16);
    write(
        &root,
        "heroes/bad/bad.info.darkest",
        b"resistances: .stun 30%\n# bad bytes \xC3\x28 in a comment\n",
    );
    write(&root, "heroes/bin/bin.info.darkest", b"\x00\x01\x02\x03");
    write(
        &root,
        "shared/buffs/x.buffs.json",
        "[".repeat(5000).as_bytes(),
    );
    let g = load_dir(&root).unwrap();
    assert_eq!(
        g.heroes["bom"]
            .resistances
            .as_ref()
            .unwrap()
            .stun
            .unwrap()
            .points(),
        10.0
    );
    assert_eq!(
        g.heroes["u16"]
            .resistances
            .as_ref()
            .unwrap()
            .stun
            .unwrap()
            .points(),
        20.0
    );
    assert_eq!(
        g.heroes["bad"]
            .resistances
            .as_ref()
            .unwrap()
            .stun
            .unwrap()
            .points(),
        30.0
    );
    assert!(!g.heroes.contains_key("bin"));
    let codes: Vec<_> = g.report.issues.iter().map(|i| i.code).collect();
    assert!(codes.contains(&IssueCode::Encoding));
    assert!(codes.contains(&IssueCode::JsonSyntax));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn loader_never_writes_to_the_install() {
    let root = temp_tree("readonly");
    write(
        &root,
        "heroes/a/a.info.darkest",
        b"resistances: .stun 10%\n",
    );
    write(&root, "shared/rules.json", b"{\"cutoffAlwaysHit\": 0.95}");
    fn snapshot(root: &Path) -> Vec<(PathBuf, u64, std::time::SystemTime)> {
        let mut out = Vec::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(d) = stack.pop() {
            for e in fs::read_dir(&d).unwrap().flatten() {
                let m = e.metadata().unwrap();
                if m.is_dir() {
                    stack.push(e.path());
                }
                // NTFS refreshes a directory's timestamp as cached in the
                // directory listing lazily (the first time a child is opened,
                // not when it is created), so a directory's mtime read through
                // `read_dir` can change across a read-only pass. Directories
                // are therefore compared by path only on Windows; any create,
                // remove or rename inside one still shows up as a path
                // difference, and every file keeps its length and mtime check.
                // Elsewhere directory mtimes stay in the comparison, which
                // also catches a transient create-then-delete.
                let mtime = if cfg!(windows) && m.is_dir() {
                    std::time::SystemTime::UNIX_EPOCH
                } else {
                    m.modified().unwrap()
                };
                out.push((e.path(), m.len(), mtime));
            }
        }
        out.sort();
        out
    }
    let before = snapshot(&root);
    load_dir(&root).unwrap();
    assert_eq!(
        before,
        snapshot(&root),
        "load_dir must not create, change or remove anything"
    );
    let _ = fs::remove_dir_all(&root);
}
