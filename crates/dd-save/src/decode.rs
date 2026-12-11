//! Decoding saves: bytes (or a file) to a [`Document`].
//!
//! The binary decoder is the vendored `ddsavelib` (see its `PROVENANCE.md`);
//! this module is the only code that talks to it, so its types never leak out.
//! The upstream library verifies most offsets and sizes and returns errors, but
//! a few malformed inputs can still make it panic; [`Document::from_bytes`]
//! catches that and returns [`DecodeError::DecoderPanic`], so bad input is an
//! error, never a crash. (The default panic hook still prints a panic line to
//! stderr when that happens; a binary that must stay quiet installs its own
//! hook, as `dd-save-dump` does.) Decoding never writes anything.

use std::fmt;
use std::path::Path;
use std::thread;
use std::time::Duration;

use ddsavelib::err::FromBinError;
use ddsavelib::{TreeError, Value as RawValue};

use crate::dson::{Document, Node, Object, SaveFormat, Value};
use crate::fsio;
use crate::textjson::{self, TextJsonError};

/// The DSON magic number at the start of every binary save.
const DSON_MAGIC: [u8; 4] = [0x01, 0xB1, 0x00, 0x00];

/// Why a save could not be decoded.
#[derive(Debug)]
pub enum DecodeError {
    /// The bytes are neither a DSON file (magic number) nor a plain-text JSON
    /// object (empty, other text, torn).
    NotDson,
    /// The file is plain-text JSON (build 28385 writes some saves that way) but
    /// could not be read; the error carries a reason and offset, never content.
    TextJson(TextJsonError),
    /// A field's type could not be identified (a field newer than the decoder's
    /// built-in table). The name is a game identifier, never player text.
    UnknownField(String),
    /// The file ended early or its sizes/offsets disagree: typically a copy
    /// taken while the game was writing (retry), or a damaged file.
    Truncated(String),
    /// The vendored decoder panicked on malformed input (caught; the process
    /// carries on). Treated like a damaged file.
    DecoderPanic,
    /// The decoded tree could not be exported (for example nested too deeply).
    Tree(TreeError),
    /// The file could not be read.
    Io(std::io::Error),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeError::NotDson => f.write_str("not a DSON save file"),
            DecodeError::TextJson(e) => e.fmt(f),
            DecodeError::UnknownField(name) => {
                write!(f, "cannot identify the type of field `{name}`")
            }
            DecodeError::Truncated(why) => write!(f, "save file is truncated or damaged: {why}"),
            DecodeError::DecoderPanic => f.write_str("save file is damaged (decoder rejected it)"),
            DecodeError::Tree(e) => write!(f, "decoded save is unusable: {e}"),
            DecodeError::Io(e) => write!(f, "cannot read save file: {e}"),
        }
    }
}

impl std::error::Error for DecodeError {}

impl DecodeError {
    /// Whether reading the file again a moment later might succeed (the game
    /// may have been mid-write).
    pub fn is_retryable(&self) -> bool {
        match self {
            DecodeError::NotDson | DecodeError::Truncated(_) | DecodeError::DecoderPanic => true,
            DecodeError::TextJson(e) => e.is_retryable(),
            DecodeError::Io(e) => {
                !matches!(e.kind(), std::io::ErrorKind::NotFound) && !fsio::is_link_refusal(e)
            }
            DecodeError::UnknownField(_) | DecodeError::Tree(_) => false,
        }
    }
}

impl From<FromBinError> for DecodeError {
    fn from(e: FromBinError) -> Self {
        match e {
            FromBinError::NotBinFile => DecodeError::NotDson,
            FromBinError::UnknownField(name) => DecodeError::UnknownField(name),
            FromBinError::IoError(e) => DecodeError::Truncated(e.to_string()),
            other => DecodeError::Truncated(format!("{other:?}")),
        }
    }
}

impl Document {
    /// Decode a save from memory, detecting the format from the content: the
    /// DSON magic number selects the binary decoder, a leading `{` the
    /// plain-text JSON reader ([`crate::textjson`]); anything else is
    /// [`DecodeError::NotDson`]. Check [`Document::format`] to see which was used.
    pub fn from_bytes(bytes: &[u8]) -> Result<Document, DecodeError> {
        if bytes.starts_with(&DSON_MAGIC) {
            Document::from_dson_bytes(bytes)
        } else if textjson::looks_like_text_json(bytes) {
            textjson::parse(bytes).map_err(DecodeError::TextJson)
        } else {
            Err(DecodeError::NotDson)
        }
    }

    /// Decode a binary DSON save from memory (no plain-text fallback).
    pub fn from_dson_bytes(bytes: &[u8]) -> Result<Document, DecodeError> {
        // The vendored decoder verifies most offsets and sizes but was not written
        // against hostile input: a few paths can still index out of range. A torn
        // or damaged copy of a save must never take the process down, so panics
        // are caught here (allocation sizes are bounded inside the decoder).
        let decoded = std::panic::catch_unwind(|| {
            let mut reader = bytes;
            ddsavelib::File::try_from_bin(&mut reader)
        });
        let file = match decoded {
            Ok(result) => result?,
            Err(_) => return Err(DecodeError::DecoderPanic),
        };
        let tree = file.to_tree().map_err(DecodeError::Tree)?;
        Ok(convert_tree(tree))
    }

    /// Read and decode a save file through a read-only handle.
    ///
    /// Prefer a copy in the tool's own data folder for long-lived work (see
    /// ADR 0001 section 4.6); this function only ever reads.
    pub fn read(path: &Path) -> Result<Document, DecodeError> {
        let bytes = fsio::read_file(path).map_err(DecodeError::Io)?;
        Document::from_bytes(&bytes)
    }

    /// Like [`Document::read`], retrying when the failure looks like a torn
    /// read (the game was writing while we read).
    pub fn read_with_retry(path: &Path, policy: RetryPolicy) -> Result<Document, DecodeError> {
        Document::read_with_retry_opts(path, policy, false)
    }

    /// [`Document::read_with_retry`] with an explicit `profile_0` opt-in
    /// for the handle's final-path check (see [`fsio::read_file_with`]).
    pub fn read_with_retry_opts(
        path: &Path,
        policy: RetryPolicy,
        allow_profile_0: bool,
    ) -> Result<Document, DecodeError> {
        let mut attempt = 0;
        loop {
            let read = fsio::read_file_with(path, allow_profile_0)
                .map_err(DecodeError::Io)
                .and_then(|b| Document::from_bytes(&b));
            match read {
                Ok(doc) => return Ok(doc),
                Err(e) if e.is_retryable() && attempt < policy.retries => {
                    attempt += 1;
                    thread::sleep(policy.delay);
                }
                Err(e) => return Err(e),
            }
        }
    }
}

/// How often and how fast [`Document::read_with_retry`] retries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Extra attempts after the first.
    pub retries: u32,
    /// Pause between attempts.
    pub delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        RetryPolicy {
            retries: 5,
            delay: Duration::from_millis(60),
        }
    }
}

fn convert_tree(tree: ddsavelib::Tree) -> Document {
    Document::new(tree.revision, SaveFormat::Dson, convert_node(tree.root))
}

fn convert_node(node: ddsavelib::Node) -> Node {
    let value = match node.value {
        RawValue::Bool(b) => Value::Bool(b),
        RawValue::TwoBool(a, b) => Value::TwoBool(a, b),
        RawValue::Int(i) => Value::Int(i),
        RawValue::Float(f) => Value::Float(f),
        RawValue::Char(c) => Value::Char(c),
        RawValue::String(s) => Value::Str(s),
        RawValue::IntVector(v) => Value::IntVec(v),
        RawValue::StringVector(v) => Value::StrVec(v),
        RawValue::FloatArray(v) => Value::FloatVec(v),
        RawValue::TwoInt(a, b) => Value::TwoInt(a, b),
        RawValue::File(tree) => Value::Embedded(Box::new(convert_tree(*tree))),
        RawValue::Object(children) => Value::Object(Object {
            nodes: children.into_iter().map(convert_node).collect(),
        }),
    };
    Node {
        name: node.name,
        value,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn garbage_is_not_dson_and_retryable() {
        for bytes in [&b""[..], b"not json", b"[1, 2]", &[0u8, 50, 145, 2]] {
            let err = Document::from_bytes(bytes).unwrap_err();
            assert!(matches!(err, DecodeError::NotDson), "{err}");
            assert!(err.is_retryable());
        }
    }

    #[test]
    fn plain_text_json_is_detected_and_dson_is_not_confused_with_it() {
        let doc = Document::from_bytes(b"{\"version\": 1, \"data\": {}}").unwrap();
        assert_eq!(doc.format(), SaveFormat::TextJson);
        // The DSON magic wins over everything after it.
        let mut dson_like = DSON_MAGIC.to_vec();
        dson_like.extend_from_slice(b"{\"version\": 1}");
        assert!(!matches!(
            Document::from_bytes(&dson_like),
            Ok(d) if d.format() == SaveFormat::TextJson
        ));
        // Torn text JSON is a retryable text error, not NotDson.
        let err = Document::from_bytes(b"{\"version\": 1, \"da").unwrap_err();
        assert!(matches!(err, DecodeError::TextJson(_)), "{err}");
        assert!(err.is_retryable());
        // The explicit DSON entry point refuses text.
        assert!(matches!(
            Document::from_dson_bytes(b"{}"),
            Err(DecodeError::NotDson)
        ));
    }

    #[test]
    fn truncated_header_does_not_panic() {
        let mut data = vec![0x01, 0xB1, 0x00, 0x00];
        data.extend_from_slice(&[0u8; 20]);
        let err = Document::from_bytes(&data).unwrap_err();
        assert!(err.is_retryable(), "{err}");
    }

    #[test]
    fn retry_policy_gives_up_after_the_configured_attempts() {
        let policy = RetryPolicy {
            retries: 2,
            delay: Duration::from_millis(1),
        };
        // A missing file is not retryable: returns immediately.
        let err =
            Document::read_with_retry(Path::new("/no/such/persist.raid.json"), policy).unwrap_err();
        assert!(matches!(err, DecodeError::Io(_)));
        assert!(!err.is_retryable());
    }
}
