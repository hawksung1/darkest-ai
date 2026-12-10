//! dd-advisor addition (NOT part of upstream ddsavelib): a read-only, owned
//! tree export of a decoded [`File`]. See PROVENANCE.md.
//!
//! Upstream keeps the decoded data private and only offers a JSON writer. The
//! JSON form cannot tell a `char` from a one-character string and cannot carry
//! duplicate field names safely through a map, so dd-save reads the typed
//! structure directly through this module. It only reads; it never mutates a
//! [`File`].

use super::{FieldIdx, FieldType, File};

/// Maximum object nesting accepted by [`File::to_tree`]. Real saves nest to
/// about 12 levels (embedded files included); the limit only protects the
/// stack against hostile input.
pub const MAX_TREE_DEPTH: usize = 128;

/// Why [`File::to_tree`] failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeError {
    /// The file has no root object.
    NoRoot,
    /// Objects are nested deeper than [`MAX_TREE_DEPTH`].
    TooDeep,
    /// A field index pointed outside the data block (corrupt file).
    Dangling,
}

impl std::fmt::Display for TreeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TreeError::NoRoot => f.write_str("file has no root object"),
            TreeError::TooDeep => f.write_str("objects are nested too deeply"),
            TreeError::Dangling => f.write_str("field index outside the data block"),
        }
    }
}

impl std::error::Error for TreeError {}

/// A decoded file as an owned tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Tree {
    /// Header revision word: the game build that wrote the file (low 16 bits),
    /// or 0 for embedded files.
    pub revision: u32,
    /// The root field (normally named `base_root`).
    pub root: Node,
}

/// One named field and its value.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub name: String,
    pub value: Value,
}

/// A field value, with the type the decoder identified.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    TwoBool(bool, bool),
    Int(i32),
    Float(f32),
    Char(char),
    String(String),
    IntVector(Vec<i32>),
    StringVector(Vec<String>),
    FloatArray(Vec<f32>),
    TwoInt(i32, i32),
    /// An embedded complete DSON file (`raw_data`, `static_save`).
    File(Box<Tree>),
    /// Child fields in file order; duplicate names are kept.
    Object(Vec<Node>),
}

impl File {
    /// Export this file as an owned [`Tree`].
    pub fn to_tree(&self) -> Result<Tree, TreeError> {
        let root = self
            .o
            .iter()
            .find(|o| o.parent.is_none())
            .ok_or(TreeError::NoRoot)?;
        Ok(Tree {
            revision: self.h.version(),
            root: self.node(root.field, 0)?,
        })
    }

    fn node(&self, idx: FieldIdx, depth: usize) -> Result<Node, TreeError> {
        if depth > MAX_TREE_DEPTH {
            return Err(TreeError::TooDeep);
        }
        let field = self.dat.get(idx).ok_or(TreeError::Dangling)?;
        let value = match &field.tipe {
            FieldType::Bool(b) => Value::Bool(*b),
            FieldType::TwoBool(a, b) => Value::TwoBool(*a, *b),
            FieldType::Int(i) => Value::Int(*i),
            FieldType::Float(f) => Value::Float(*f),
            FieldType::Char(c) => Value::Char(*c),
            FieldType::String(s) => Value::String(s.to_string()),
            FieldType::IntVector(v) => Value::IntVector(v.to_vec()),
            FieldType::StringVector(v) => Value::StringVector(v.to_vec()),
            FieldType::FloatArray(v) => Value::FloatArray(v.to_vec()),
            FieldType::TwoInt(a, b) => Value::TwoInt(*a, *b),
            FieldType::File(Some(f)) => Value::File(Box::new(f.to_tree()?)),
            // Decoding always fills embedded files; `None` only exists while
            // a file is being built.
            FieldType::File(None) => return Err(TreeError::Dangling),
            FieldType::Object(children) => {
                let mut out = Vec::with_capacity(children.len());
                for &c in children.iter() {
                    out.push(self.node(c, depth + 1)?);
                }
                Value::Object(out)
            }
        };
        Ok(Node {
            name: field.name.to_string(),
            value,
        })
    }
}
