//! A small parser for the subset of Valve's text KeyValues format ("VDF") that
//! Steam uses in `libraryfolders.vdf` and `appmanifest_*.acf`.
//!
//! Supported: quoted and unquoted tokens, nested `{ }` blocks, `//` line
//! comments, and the escapes `\\`, `\"`, `\n`, `\t`. Not supported (not needed
//! for these files): `#include`/`#base` and conditionals. Key lookup is case
//! insensitive, as in Steam. The parser never panics; malformed input gives an
//! error with a byte offset.

use std::fmt;

/// A parsed value: a string or a nested block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VdfValue {
    /// A text value.
    Str(String),
    /// A block of key/value pairs (order and duplicate keys preserved).
    Block(Vec<(String, VdfValue)>),
}

/// A parse failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VdfError {
    /// Byte offset where parsing stopped.
    pub offset: usize,
    /// What was wrong.
    pub message: &'static str,
}

impl fmt::Display for VdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid VDF at byte {}: {}", self.offset, self.message)
    }
}

impl std::error::Error for VdfError {}

/// Nesting limit, to keep hostile input from exhausting the stack.
const MAX_DEPTH: usize = 32;

/// Parse a document into its top-level pairs (normally exactly one).
pub fn parse(text: &str) -> Result<Vec<(String, VdfValue)>, VdfError> {
    let mut p = Parser {
        bytes: text.as_bytes(),
        text,
        pos: 0,
    };
    let pairs = p.parse_pairs(0, true)?;
    Ok(pairs)
}

impl VdfValue {
    /// The text, if this is a string.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            VdfValue::Str(s) => Some(s),
            VdfValue::Block(_) => None,
        }
    }

    /// The pairs, if this is a block.
    pub fn as_block(&self) -> Option<&[(String, VdfValue)]> {
        match self {
            VdfValue::Block(b) => Some(b),
            VdfValue::Str(_) => None,
        }
    }

    /// First child with this key (case-insensitive), if this is a block.
    pub fn get(&self, key: &str) -> Option<&VdfValue> {
        get(self.as_block()?, key)
    }
}

/// First pair with `key` (case-insensitive).
pub fn get<'a>(pairs: &'a [(String, VdfValue)], key: &str) -> Option<&'a VdfValue> {
    pairs
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}

struct Parser<'a> {
    bytes: &'a [u8],
    text: &'a str,
    pos: usize,
}

impl Parser<'_> {
    fn err<T>(&self, message: &'static str) -> Result<T, VdfError> {
        Err(VdfError {
            offset: self.pos,
            message,
        })
    }

    fn skip_trivia(&mut self) {
        loop {
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
            // Also skip a UTF-8 byte order mark at the start.
            if self.bytes[self.pos..].starts_with(&[0xEF, 0xBB, 0xBF]) {
                self.pos += 3;
                continue;
            }
            if self.bytes[self.pos..].starts_with(b"//") {
                while self.pos < self.bytes.len() && self.bytes[self.pos] != b'\n' {
                    self.pos += 1;
                }
                continue;
            }
            break;
        }
    }

    fn parse_pairs(
        &mut self,
        depth: usize,
        top: bool,
    ) -> Result<Vec<(String, VdfValue)>, VdfError> {
        if depth > MAX_DEPTH {
            return self.err("nested too deeply");
        }
        let mut pairs = Vec::new();
        loop {
            self.skip_trivia();
            match self.bytes.get(self.pos) {
                None if top => return Ok(pairs),
                None => return self.err("unexpected end of input inside a block"),
                Some(b'}') if !top => {
                    self.pos += 1;
                    return Ok(pairs);
                }
                Some(b'}') => return self.err("unmatched `}`"),
                Some(b'{') => return self.err("`{` without a key"),
                Some(_) => {}
            }
            let key = self.parse_token()?;
            self.skip_trivia();
            let value = match self.bytes.get(self.pos) {
                None => return self.err("key without a value"),
                Some(b'{') => {
                    self.pos += 1;
                    VdfValue::Block(self.parse_pairs(depth + 1, false)?)
                }
                Some(b'}') => return self.err("key without a value"),
                Some(_) => VdfValue::Str(self.parse_token()?),
            };
            pairs.push((key, value));
        }
    }

    fn parse_token(&mut self) -> Result<String, VdfError> {
        if self.bytes.get(self.pos) == Some(&b'"') {
            self.pos += 1;
            let mut out = String::new();
            loop {
                let Some(&b) = self.bytes.get(self.pos) else {
                    return self.err("unterminated quoted string");
                };
                match b {
                    b'"' => {
                        self.pos += 1;
                        return Ok(out);
                    }
                    b'\\' => {
                        let Some(&esc) = self.bytes.get(self.pos + 1) else {
                            return self.err("unterminated escape");
                        };
                        match esc {
                            b'\\' => out.push('\\'),
                            b'"' => out.push('"'),
                            b'n' => out.push('\n'),
                            b't' => out.push('\t'),
                            // Unknown escape: keep it as written, like Steam does.
                            other => {
                                out.push('\\');
                                out.push(other as char);
                            }
                        }
                        self.pos += 2;
                    }
                    _ => {
                        // Copy one full UTF-8 character.
                        let rest = &self.text[self.pos..];
                        let ch = rest.chars().next().unwrap_or('\u{FFFD}');
                        out.push(ch);
                        self.pos += ch.len_utf8();
                    }
                }
            }
        }
        let start = self.pos;
        while let Some(&b) = self.bytes.get(self.pos) {
            if b.is_ascii_whitespace() || matches!(b, b'{' | b'}' | b'"') {
                break;
            }
            self.pos += 1;
        }
        if start == self.pos {
            return self.err("expected a token");
        }
        Ok(self.text[start..self.pos].to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_modern_libraryfolders_shape() {
        let text = r#"
"libraryfolders"
{
    "0"
    {
        "path"      "C:\\Program Files (x86)\\Steam"
        "label"     ""
        "apps"
        {
            "228980"    "123"
        }
    }
    "1" { "path" "X:\\Steam" "apps" { "262060" "4567890" } }
}"#;
        let top = parse(text).unwrap();
        assert_eq!(top.len(), 1);
        let lib = &top[0].1;
        assert_eq!(top[0].0, "libraryfolders");
        let first = lib.get("0").unwrap();
        assert_eq!(
            first.get("path").unwrap().as_str(),
            Some(r"C:\Program Files (x86)\Steam")
        );
        assert_eq!(
            first.get("PATH").unwrap().as_str(),
            Some(r"C:\Program Files (x86)\Steam")
        );
        assert_eq!(
            lib.get("1")
                .unwrap()
                .get("apps")
                .unwrap()
                .get("262060")
                .unwrap()
                .as_str(),
            Some("4567890")
        );
    }

    #[test]
    fn handles_comments_bom_unquoted_and_escapes() {
        let text = "\u{feff}// header\n\"a\" { b c // trailing\n \"q\" \"x\\\"y\\ttab\" }";
        let top = parse(text).unwrap();
        let a = &top[0].1;
        assert_eq!(a.get("b").unwrap().as_str(), Some("c"));
        assert_eq!(a.get("q").unwrap().as_str(), Some("x\"y\ttab"));
    }

    #[test]
    fn keeps_non_ascii_text_intact() {
        let top = parse("\"k\" \"한글 경로\"").unwrap();
        assert_eq!(top[0].1.as_str(), Some("한글 경로"));
    }

    #[test]
    fn malformed_input_is_an_error_not_a_panic() {
        for bad in [
            "\"a\" {",
            "\"a\"",
            "}",
            "{ \"a\" \"b\" }",
            "\"a\" \"unterminated",
            "\"a\" { \"b\" }",
            "\"a\\",
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn deep_nesting_is_rejected() {
        let mut text = String::new();
        for _ in 0..100 {
            text.push_str("\"k\" {");
        }
        assert_eq!(parse(&text).unwrap_err().message, "nested too deeply");
    }

    #[test]
    fn empty_input_is_an_empty_document() {
        assert_eq!(parse("  \n").unwrap(), vec![]);
    }
}
