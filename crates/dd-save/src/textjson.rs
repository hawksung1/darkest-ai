//! Reader for the plain-text JSON saves of newer game builds.
//!
//! Build 28385 writes `persist.upgrades.json` and `persist.loading_screen.json`
//! as ordinary text JSON (CRLF line ends, 4-space indent) instead of the binary
//! DSON container, although the file name still ends in `.json`. The binary
//! files of the same build (`persist.raid`, `persist.map`, `persist.game`,
//! `persist.roster`, `persist.estate`, `persist.tutorial`) are still DSON
//! [observed on one profile; copies are not in the repo]. [`Document::from_bytes`]
//! picks the format from the content: the DSON magic number, or else a leading
//! `{` (after an optional UTF-8 byte order mark and whitespace).
//!
//! The text is read into the same tree as DSON ([`Document`], [`Node`],
//! [`Value`]) so every accessor works on both, with these mapping rules:
//!
//! * The root is a synthetic object named `base_root` holding the top-level
//!   members exactly as written (`version`, `data`, ...). Text JSON has no build
//!   word: [`Document::build`] is `None`; [`Document::format`] is
//!   [`SaveFormat::TextJson`].
//! * Member order and duplicate names are preserved, like in DSON.
//! * Integers in `i32` range become [`Value::Int`]. Integers in `0..=u32::MAX`
//!   that do not fit `i32` become the `i32` with the same 32 bits, because that
//!   is how DSON stores name hashes (`tree_id` values such as `3272252003`
//!   exist). Any other integer is an error ([`TextJsonReason::IntegerOutOfRange`]);
//!   nothing is rounded or clamped.
//! * Numbers with a fraction or exponent become [`Value::Float`] (`f32`, the
//!   precision of the game's own floats); one that does not fit `f32` is an error.
//! * Arrays of integers become [`Value::IntVec`], of numbers with at least one
//!   fraction [`Value::FloatVec`], of strings [`Value::StrVec`]. An array of
//!   objects becomes an object keyed `"0"`, `"1"`, ... (the DSON convention, so
//!   [`Object::indexed`](crate::Object::indexed) works). An **empty array becomes an
//!   empty object**: the element type is unknowable. Arrays of booleans, nested
//!   arrays and mixed arrays are errors.
//! * `null` is an error ([`TextJsonReason::UnsupportedValue`]): the game writes
//!   none, and a typed default would be a guess.
//!
//! Nothing in error values quotes file content (only a reason and a byte
//! offset), so errors are safe to print.

use std::fmt;

use crate::dson::{Document, Node, Object, SaveFormat, Value};

/// Deepest nesting accepted (real files nest 3 to 5 levels).
const MAX_DEPTH: usize = 64;

/// Why a text JSON file could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextJsonReason {
    /// The text ends inside a value (typically a copy taken while the game was
    /// writing: retry).
    UnexpectedEnd,
    /// A byte that JSON does not allow at this position.
    UnexpectedByte,
    /// A string is not valid UTF-8.
    InvalidUtf8,
    /// A bad escape sequence in a string, including a lone surrogate.
    InvalidEscape,
    /// A malformed number.
    InvalidNumber,
    /// An integer outside `i32` and `0..=u32::MAX`, or a float outside `f32`.
    IntegerOutOfRange,
    /// A JSON construct the tree cannot represent (`null`, an array of booleans,
    /// nested or mixed arrays).
    UnsupportedValue,
    /// Nested deeper than the limit.
    TooDeep,
    /// Content after the closing brace of the root object.
    TrailingData,
    /// The top-level value is not an object.
    NotAnObject,
}

impl TextJsonReason {
    fn text(self) -> &'static str {
        match self {
            TextJsonReason::UnexpectedEnd => "the text ends early",
            TextJsonReason::UnexpectedByte => "unexpected character",
            TextJsonReason::InvalidUtf8 => "invalid UTF-8 in a string",
            TextJsonReason::InvalidEscape => "invalid escape sequence in a string",
            TextJsonReason::InvalidNumber => "malformed number",
            TextJsonReason::IntegerOutOfRange => "number out of range",
            TextJsonReason::UnsupportedValue => "value the save tree cannot represent",
            TextJsonReason::TooDeep => "nested too deeply",
            TextJsonReason::TrailingData => "data after the end of the document",
            TextJsonReason::NotAnObject => "top level is not an object",
        }
    }
}

/// A text JSON parse failure: a reason and the byte offset where it was found.
/// Never contains file content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextJsonError {
    /// What went wrong.
    pub reason: TextJsonReason,
    /// Byte offset in the input.
    pub offset: usize,
}

impl fmt::Display for TextJsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "plain-text JSON save is unreadable: {} (byte {})",
            self.reason.text(),
            self.offset
        )
    }
}

impl std::error::Error for TextJsonError {}

impl TextJsonError {
    /// Whether reading again a moment later might succeed (the file may have
    /// been caught mid-write).
    pub fn is_retryable(&self) -> bool {
        // A torn copy can end anywhere, so almost any reason can be a torn read;
        // only a structurally different file (not an object) is final.
        !matches!(self.reason, TextJsonReason::NotAnObject)
    }
}

/// Whether the bytes look like a text JSON object (after an optional byte order
/// mark and whitespace). A cheap check, not validation.
pub fn looks_like_text_json(bytes: &[u8]) -> bool {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    bytes
        .iter()
        .copied()
        .find(|b| !b.is_ascii_whitespace())
        .is_some_and(|b| b == b'{')
}

/// Parse text JSON into a [`Document`] (rules in the module docs).
pub fn parse(bytes: &[u8]) -> Result<Document, TextJsonError> {
    let mut p = Parser {
        bytes,
        pos: if bytes.starts_with(b"\xEF\xBB\xBF") {
            3
        } else {
            0
        },
    };
    p.skip_ws();
    if p.peek() != Some(b'{') {
        return Err(if p.peek().is_none() {
            p.err(TextJsonReason::UnexpectedEnd)
        } else {
            p.err(TextJsonReason::NotAnObject)
        });
    }
    let root = p.parse_object(1)?;
    p.skip_ws();
    if p.pos < bytes.len() {
        return Err(p.err(TextJsonReason::TrailingData));
    }
    Ok(Document::new(
        0,
        SaveFormat::TextJson,
        Node {
            name: "base_root".to_owned(),
            value: Value::Object(root),
        },
    ))
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Parser<'_> {
    fn err(&self, reason: TextJsonReason) -> TextJsonError {
        TextJsonError {
            reason,
            offset: self.pos,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while self
            .peek()
            .is_some_and(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        {
            self.pos += 1;
        }
    }

    fn expect(&mut self, byte: u8) -> Result<(), TextJsonError> {
        match self.peek() {
            Some(b) if b == byte => {
                self.pos += 1;
                Ok(())
            }
            Some(_) => Err(self.err(TextJsonReason::UnexpectedByte)),
            None => Err(self.err(TextJsonReason::UnexpectedEnd)),
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<Value, TextJsonError> {
        self.skip_ws();
        match self.peek() {
            None => Err(self.err(TextJsonReason::UnexpectedEnd)),
            Some(b'{') => Ok(Value::Object(self.parse_object(depth + 1)?)),
            Some(b'[') => self.parse_array(depth + 1),
            Some(b'"') => Ok(Value::Str(self.parse_string()?)),
            Some(b't') => self.literal(b"true", Value::Bool(true)),
            Some(b'f') => self.literal(b"false", Value::Bool(false)),
            Some(b'n') => {
                // `null` is spelled correctly or not, but it is never accepted.
                Err(self.err(TextJsonReason::UnsupportedValue))
            }
            Some(b'-' | b'0'..=b'9') => self.parse_number(),
            Some(_) => Err(self.err(TextJsonReason::UnexpectedByte)),
        }
    }

    fn literal(&mut self, word: &[u8], value: Value) -> Result<Value, TextJsonError> {
        if self.bytes[self.pos..].starts_with(word) {
            self.pos += word.len();
            Ok(value)
        } else if word.starts_with(&self.bytes[self.pos..]) {
            Err(self.err(TextJsonReason::UnexpectedEnd))
        } else {
            Err(self.err(TextJsonReason::UnexpectedByte))
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<Object, TextJsonError> {
        if depth > MAX_DEPTH {
            return Err(self.err(TextJsonReason::TooDeep));
        }
        self.expect(b'{')?;
        let mut nodes = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Object { nodes });
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(self.err(if self.peek().is_none() {
                    TextJsonReason::UnexpectedEnd
                } else {
                    TextJsonReason::UnexpectedByte
                }));
            }
            let name = self.parse_string()?;
            self.skip_ws();
            self.expect(b':')?;
            let value = self.parse_value(depth)?;
            nodes.push(Node { name, value });
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Object { nodes });
                }
                Some(_) => return Err(self.err(TextJsonReason::UnexpectedByte)),
                None => return Err(self.err(TextJsonReason::UnexpectedEnd)),
            }
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<Value, TextJsonError> {
        if depth > MAX_DEPTH {
            return Err(self.err(TextJsonReason::TooDeep));
        }
        self.expect(b'[')?;
        let mut items: Vec<Value> = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Value::Object(Object::default()));
        }
        loop {
            items.push(self.parse_value(depth)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    break;
                }
                Some(_) => return Err(self.err(TextJsonReason::UnexpectedByte)),
                None => return Err(self.err(TextJsonReason::UnexpectedEnd)),
            }
        }
        self.classify_array(items)
    }

    fn classify_array(&self, items: Vec<Value>) -> Result<Value, TextJsonError> {
        let unsupported = || self.err(TextJsonReason::UnsupportedValue);
        if items.iter().all(|v| matches!(v, Value::Int(_))) {
            return Ok(Value::IntVec(
                items.iter().filter_map(Value::as_i32).collect(),
            ));
        }
        if items
            .iter()
            .all(|v| matches!(v, Value::Int(_) | Value::Float(_)))
        {
            return Ok(Value::FloatVec(
                items
                    .iter()
                    .filter_map(Value::as_f32_lenient_exact)
                    .collect(),
            ));
        }
        if items.iter().all(|v| matches!(v, Value::Str(_))) {
            return Ok(Value::StrVec(
                items
                    .into_iter()
                    .filter_map(|v| match v {
                        Value::Str(s) => Some(s),
                        _ => None,
                    })
                    .collect(),
            ));
        }
        if items.iter().all(|v| matches!(v, Value::Object(_))) {
            return Ok(Value::Object(Object {
                nodes: items
                    .into_iter()
                    .enumerate()
                    .map(|(i, value)| Node {
                        name: i.to_string(),
                        value,
                    })
                    .collect(),
            }));
        }
        Err(unsupported())
    }

    fn parse_number(&mut self) -> Result<Value, TextJsonError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => self.skip_digits(),
            Some(_) => return Err(self.err(TextJsonReason::InvalidNumber)),
            None => return Err(self.err(TextJsonReason::UnexpectedEnd)),
        }
        // A leading zero ends the integer part, so "01" leaves a stray `1`
        // that the caller rejects as an unexpected byte.
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            let digits = self.pos;
            self.skip_digits();
            if self.pos == digits {
                return Err(self.err(TextJsonReason::InvalidNumber));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let digits = self.pos;
            self.skip_digits();
            if self.pos == digits {
                return Err(self.err(TextJsonReason::InvalidNumber));
            }
        }
        // The slice is ASCII digits and signs only, so it is valid UTF-8.
        let text = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| self.err(TextJsonReason::InvalidNumber))?;
        if is_float {
            let value: f64 = text
                .parse()
                .map_err(|_| self.err(TextJsonReason::InvalidNumber))?;
            let narrowed = value as f32;
            if !narrowed.is_finite() {
                return Err(self.err(TextJsonReason::IntegerOutOfRange));
            }
            Ok(Value::Float(narrowed))
        } else {
            let value: i64 = text
                .parse()
                .map_err(|_| self.err(TextJsonReason::IntegerOutOfRange))?;
            if let Ok(small) = i32::try_from(value) {
                Ok(Value::Int(small))
            } else if let Ok(hash) = u32::try_from(value) {
                // Same 32 bits as DSON stores for name hashes.
                Ok(Value::Int(hash as i32))
            } else {
                Err(self.err(TextJsonReason::IntegerOutOfRange))
            }
        }
    }

    fn skip_digits(&mut self) {
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.pos += 1;
        }
    }

    fn parse_string(&mut self) -> Result<String, TextJsonError> {
        self.expect(b'"')?;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(b) = self.peek() else {
                return Err(self.err(TextJsonReason::UnexpectedEnd));
            };
            match b {
                b'"' => {
                    self.pos += 1;
                    return String::from_utf8(out)
                        .map_err(|_| self.err(TextJsonReason::InvalidUtf8));
                }
                b'\\' => {
                    self.pos += 1;
                    let Some(esc) = self.peek() else {
                        return Err(self.err(TextJsonReason::UnexpectedEnd));
                    };
                    self.pos += 1;
                    match esc {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(0x08),
                        b'f' => out.push(0x0C),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let ch = self.parse_unicode_escape()?;
                            let mut buf = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        _ => return Err(self.err(TextJsonReason::InvalidEscape)),
                    }
                }
                0x00..=0x1F => return Err(self.err(TextJsonReason::UnexpectedByte)),
                _ => {
                    out.push(b);
                    self.pos += 1;
                }
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, TextJsonError> {
        let mut value = 0u32;
        for _ in 0..4 {
            let Some(b) = self.peek() else {
                return Err(self.err(TextJsonReason::UnexpectedEnd));
            };
            let digit = (b as char)
                .to_digit(16)
                .ok_or_else(|| self.err(TextJsonReason::InvalidEscape))?;
            value = value * 16 + digit;
            self.pos += 1;
        }
        Ok(value)
    }

    fn parse_unicode_escape(&mut self) -> Result<char, TextJsonError> {
        let first = self.hex4()?;
        let code = if (0xD800..0xDC00).contains(&first) {
            // High surrogate: must be followed by `\uDC00..DFFF`.
            if self.bytes[self.pos..].starts_with(b"\\u") {
                self.pos += 2;
                let second = self.hex4()?;
                if !(0xDC00..0xE000).contains(&second) {
                    return Err(self.err(TextJsonReason::InvalidEscape));
                }
                0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00)
            } else if self.pos >= self.bytes.len() {
                return Err(self.err(TextJsonReason::UnexpectedEnd));
            } else {
                return Err(self.err(TextJsonReason::InvalidEscape));
            }
        } else if (0xDC00..0xE000).contains(&first) {
            return Err(self.err(TextJsonReason::InvalidEscape));
        } else {
            first
        };
        char::from_u32(code).ok_or_else(|| self.err(TextJsonReason::InvalidEscape))
    }
}

impl Value {
    /// An `Int` holding a number, or a `Float`, as an exact `f32` (used only to
    /// widen integers of a mixed numeric array; large integers lose precision
    /// like any `f32`).
    fn as_f32_lenient_exact(&self) -> Option<f32> {
        match self {
            Value::Int(i) => Some(*i as f32),
            Value::Float(f) => Some(*f),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_ok(text: &str) -> Document {
        parse(text.as_bytes()).unwrap_or_else(|e| panic!("{text:?}: {e}"))
    }

    fn reason(text: &str) -> TextJsonReason {
        parse(text.as_bytes()).unwrap_err().reason
    }

    #[test]
    fn detects_text_json_with_bom_and_whitespace() {
        assert!(looks_like_text_json(b"{}"));
        assert!(looks_like_text_json(b"\r\n  \t{\"a\":1}"));
        assert!(looks_like_text_json(b"\xEF\xBB\xBF{\"a\":1}"));
        assert!(!looks_like_text_json(b""));
        assert!(!looks_like_text_json(b"   "));
        assert!(!looks_like_text_json(b"[1]"));
        assert!(!looks_like_text_json(&[0x01, 0xB1, 0x00, 0x00, b'{']));
    }

    #[test]
    fn maps_scalars_arrays_and_keeps_order_and_duplicates() {
        let doc = parse_ok(
            "{\r\n \"version\": 3,\r\n \"b\": true,\r\n \"f\": 0.5,\r\n \"s\": \"x\\u00e9\\n\",\r\n \"dup\": 1,\r\n \"dup\": 2,\r\n \"ints\": [1, -2],\r\n \"fl\": [1, 2.5],\r\n \"strs\": [\"a\", \"b\"],\r\n \"objs\": [{\"k\": 1}, {\"k\": 2}],\r\n \"empty\": []\r\n}",
        );
        assert_eq!(doc.format(), SaveFormat::TextJson);
        assert_eq!(doc.build(), None);
        assert_eq!(doc.root().name, "base_root");
        let names: Vec<_> = doc
            .root_object()
            .unwrap()
            .nodes()
            .iter()
            .map(|n| n.name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "version", "b", "f", "s", "dup", "dup", "ints", "fl", "strs", "objs", "empty"
            ]
        );
        assert_eq!(doc.get(&["version"]), Some(&Value::Int(3)));
        assert_eq!(doc.get(&["b"]), Some(&Value::Bool(true)));
        assert_eq!(doc.get(&["f"]), Some(&Value::Float(0.5)));
        assert_eq!(doc.get(&["s"]), Some(&Value::Str("x\u{e9}\n".into())));
        assert_eq!(doc.get(&["dup"]), Some(&Value::Int(1)));
        assert_eq!(doc.get(&["ints"]), Some(&Value::IntVec(vec![1, -2])));
        assert_eq!(doc.get(&["fl"]), Some(&Value::FloatVec(vec![1.0, 2.5])));
        assert_eq!(
            doc.get(&["strs"]),
            Some(&Value::StrVec(vec!["a".into(), "b".into()]))
        );
        let objs = doc.get(&["objs"]).unwrap().as_object().unwrap();
        assert_eq!(objs.indexed().map(|(k, _)| k).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(doc.get(&["objs", "1", "k"]), Some(&Value::Int(2)));
        // An empty array has no element type: an empty object, not a typed vector.
        assert_eq!(doc.get(&["empty"]), Some(&Value::Object(Object::default())));
    }

    #[test]
    fn u32_hashes_keep_their_bits_like_dson() {
        let doc = parse_ok("{\"a\": 3272252003, \"b\": 4294967295, \"c\": -1, \"d\": 2147483647}");
        assert_eq!(doc.get(&["a"]), Some(&Value::Int(3_272_252_003u32 as i32)));
        assert_eq!(doc.get(&["b"]), Some(&Value::Int(-1)));
        assert_eq!(doc.get(&["c"]), Some(&Value::Int(-1)));
        assert_eq!(doc.get(&["d"]), Some(&Value::Int(i32::MAX)));
        assert_eq!(
            doc.get(&["a"]).unwrap().as_i32().map(|i| i as u32),
            Some(3_272_252_003)
        );
    }

    #[test]
    fn out_of_range_numbers_are_errors_not_clamps() {
        assert_eq!(
            reason("{\"a\": 4294967296}"),
            TextJsonReason::IntegerOutOfRange
        );
        assert_eq!(
            reason("{\"a\": -2147483649}"),
            TextJsonReason::IntegerOutOfRange
        );
        assert_eq!(
            reason("{\"a\": 99999999999999999999}"),
            TextJsonReason::IntegerOutOfRange
        );
        assert_eq!(reason("{\"a\": 1e999}"), TextJsonReason::IntegerOutOfRange);
    }

    #[test]
    fn unrepresentable_values_are_errors() {
        for text in [
            "{\"a\": null}",
            "{\"a\": [true, false]}",
            "{\"a\": [[1]]}",
            "{\"a\": [1, \"x\"]}",
            "{\"a\": [{\"k\": 1}, 2]}",
        ] {
            assert_eq!(reason(text), TextJsonReason::UnsupportedValue, "{text}");
        }
    }

    #[test]
    fn malformed_text_is_rejected_with_a_reason_and_no_panic() {
        assert_eq!(reason(""), TextJsonReason::UnexpectedEnd);
        assert_eq!(reason("[1]"), TextJsonReason::NotAnObject);
        assert_eq!(reason("{\"a\": 1} x"), TextJsonReason::TrailingData);
        assert_eq!(reason("{\"a\": 1"), TextJsonReason::UnexpectedEnd);
        assert_eq!(reason("{\"a\": "), TextJsonReason::UnexpectedEnd);
        assert_eq!(reason("{\"a\" 1}"), TextJsonReason::UnexpectedByte);
        assert_eq!(reason("{a: 1}"), TextJsonReason::UnexpectedByte);
        assert_eq!(reason("{\"a\": 01}"), TextJsonReason::UnexpectedByte);
        assert_eq!(reason("{\"a\": 1.}"), TextJsonReason::InvalidNumber);
        assert_eq!(reason("{\"a\": -}"), TextJsonReason::InvalidNumber);
        assert_eq!(reason("{\"a\": tru}"), TextJsonReason::UnexpectedByte);
        assert_eq!(reason("{\"a\": tr"), TextJsonReason::UnexpectedEnd);
        assert_eq!(reason("{\"a\": \"\\x\"}"), TextJsonReason::InvalidEscape);
        assert_eq!(
            reason("{\"a\": \"\\ud800\"}"),
            TextJsonReason::InvalidEscape
        );
        assert_eq!(
            reason("{\"a\": \"\\udc00\"}"),
            TextJsonReason::InvalidEscape
        );
        assert_eq!(reason("{\"a\": \"a\nb\"}"), TextJsonReason::UnexpectedByte);
        assert_eq!(
            parse(b"{\"a\": \"\xff\"}").unwrap_err().reason,
            TextJsonReason::InvalidUtf8
        );
    }

    #[test]
    fn surrogate_pairs_decode() {
        let doc = parse_ok("{\"a\": \"\\ud83d\\ude00\"}");
        assert_eq!(doc.get(&["a"]), Some(&Value::Str("\u{1F600}".into())));
    }

    #[test]
    fn depth_is_limited_without_overflowing_the_stack() {
        let deep = format!("{}1{}", "{\"a\":".repeat(100), "}".repeat(100));
        assert_eq!(reason(&deep), TextJsonReason::TooDeep);
        let deep_arrays = format!("{{\"a\":{}1{}}}", "[".repeat(5000), "]".repeat(5000));
        assert_eq!(reason(&deep_arrays), TextJsonReason::TooDeep);
        let ok = format!("{}1{}", "{\"a\":".repeat(20), "}".repeat(20));
        parse_ok(&ok);
    }

    #[test]
    fn errors_never_quote_the_content_and_every_prefix_is_handled() {
        let text = "{\"secret_player_name\": \"Sir Bobbington\", \"n\": [1, 2.5, 3]}";
        for end in 0..text.len() {
            if let Err(e) = parse(&text.as_bytes()[..end]) {
                let shown = e.to_string();
                assert!(!shown.contains("Bobbington") && !shown.contains("secret"));
                assert!(e.is_retryable() || e.reason == TextJsonReason::NotAnObject);
            }
        }
        parse_ok(text);
    }
}
