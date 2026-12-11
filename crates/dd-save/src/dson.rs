//! The dynamic tree a decoded save becomes: [`Document`], [`Node`], [`Value`].
//!
//! The tree keeps **every** field the decoder produced, in file order and
//! including duplicate names, so fields this crate has no typed view for are
//! never dropped. Typed views ([`crate::views`]) are read-only projections over
//! it. Nothing in the tree is guessed: a field the typed views cannot read is
//! simply absent from the view (`None`), never defaulted.
//!
//! Hashed values: the format stores many ids (room ids, dungeon history, skill
//! cooldown keys) as 32-bit name hashes. They stay [`Value::Int`]; resolve them
//! with [`crate::names::NameTable`] when you want a name.
//!
//! Float caveat: the decoder identifies `float` fields by a built-in list of
//! field names, so a float the list does not know arrives as [`Value::Int`]
//! holding the IEEE-754 bit pattern (for example `torchlight`, `initiative`).
//! [`Value::as_f32_lenient`] reads either form; use it only for fields known to
//! be floats.

use std::fmt;

/// Which on-disk format a [`Document`] was decoded from.
///
/// Both formats end up in the same tree, so typed views and `Document::get`
/// work on either; only the schema of the file differs (see the module docs of
/// [`crate::textjson`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SaveFormat {
    /// The binary DSON container (magic `01 B1 00 00`): almost every
    /// `persist.*.json` file, despite the extension.
    #[default]
    Dson,
    /// Plain-text JSON. Seen in build 28385 for `persist.upgrades.json` and
    /// `persist.loading_screen.json`. Numbers and arrays are mapped as
    /// described in [`crate::textjson`].
    TextJson,
}

impl SaveFormat {
    /// Short stable label (`dson`, `text_json`) used in the redacted dump.
    pub fn label(self) -> &'static str {
        match self {
            SaveFormat::Dson => "dson",
            SaveFormat::TextJson => "text_json",
        }
    }
}

/// A decoded save file (binary DSON or plain-text JSON, see [`SaveFormat`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    pub(crate) revision: u32,
    pub(crate) format: SaveFormat,
    pub(crate) root: Node,
}

impl Document {
    pub(crate) fn new(revision: u32, format: SaveFormat, root: Node) -> Document {
        Document {
            revision,
            format,
            root,
        }
    }

    /// The on-disk format the file was decoded from.
    pub fn format(&self) -> SaveFormat {
        self.format
    }

    /// The raw header revision word. The game build is in its upper 16 bits;
    /// see [`Document::build`]. Embedded files carry 0.
    pub fn revision(&self) -> u32 {
        self.revision
    }

    /// The game build that wrote the file (`None` for embedded files, which
    /// store 0, and for plain-text JSON files, which carry no build). Example:
    /// build 25688 is stored as bytes `00 00 58 64`.
    pub fn build(&self) -> Option<u16> {
        let build = (self.revision >> 16) as u16;
        (build != 0).then_some(build)
    }

    /// The root field (normally named `base_root`).
    pub fn root(&self) -> &Node {
        &self.root
    }

    /// The root object, if the root is an object (it always is in game files).
    pub fn root_object(&self) -> Option<&Object> {
        self.root.value.as_object()
    }

    /// Look up a value by field path below the root, for example
    /// `doc.get(&["raid_instance", "dungeon"])`.
    pub fn get(&self, path: &[&str]) -> Option<&Value> {
        self.root_object()?.get_path(path)
    }

    /// Counts and limits for the whole tree, embedded files included.
    pub fn stats(&self) -> TreeStats {
        let mut stats = TreeStats::default();
        collect_stats(&self.root, 1, &mut stats);
        stats
    }
}

/// One named field.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// The field name as stored in the file (plain text, a game identifier).
    pub name: String,
    /// The field value.
    pub value: Value,
}

/// A field value with the type the decoder identified.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// One byte boolean.
    Bool(bool),
    /// Two 4-byte booleans (the `profile_options` values).
    TwoBool(bool, bool),
    /// 32-bit signed integer (also name hashes, and unlisted floats as bits).
    Int(i32),
    /// 32-bit float.
    Float(f32),
    /// One ASCII character.
    Char(char),
    /// Text. Player-chosen text (hero and estate names) is stored this way.
    Str(String),
    /// Integer array.
    IntVec(Vec<i32>),
    /// String array.
    StrVec(Vec<String>),
    /// Float array.
    FloatVec(Vec<f32>),
    /// Pair of integers.
    TwoInt(i32, i32),
    /// An embedded complete DSON file (`raw_data`, `static_save`).
    Embedded(Box<Document>),
    /// Child fields.
    Object(Object),
}

/// An ordered list of child fields. Names can repeat; arrays are objects whose
/// keys are decimal indices (`"0"`, `"1"`, ...).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Object {
    pub(crate) nodes: Vec<Node>,
}

impl Object {
    /// The child fields in file order.
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// Number of child fields.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Whether there are no child fields.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// The first child called `name`.
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.nodes.iter().find(|n| n.name == name).map(|n| &n.value)
    }

    /// All children called `name` (duplicates are legal in the format).
    pub fn get_all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Value> + 'a {
        self.nodes
            .iter()
            .filter(move |n| n.name == name)
            .map(|n| &n.value)
    }

    /// Follow a path of child names.
    pub fn get_path(&self, path: &[&str]) -> Option<&Value> {
        let (first, rest) = path.split_first()?;
        let mut value = self.get(first)?;
        for name in rest {
            value = value.as_object()?.get(name)?;
        }
        Some(value)
    }

    /// Integer child; `None` if missing or not an integer.
    pub fn i32(&self, name: &str) -> Option<i32> {
        self.get(name)?.as_i32()
    }

    /// Float child (strict: only fields the decoder knows are floats).
    pub fn f32(&self, name: &str) -> Option<f32> {
        self.get(name)?.as_f32()
    }

    /// Float child that may arrive as integer bits (see the module docs).
    pub fn f32_lenient(&self, name: &str) -> Option<f32> {
        self.get(name)?.as_f32_lenient()
    }

    /// Boolean child.
    pub fn bool(&self, name: &str) -> Option<bool> {
        self.get(name)?.as_bool()
    }

    /// Text child.
    pub fn str(&self, name: &str) -> Option<&str> {
        self.get(name)?.as_str()
    }

    /// Object child.
    pub fn object(&self, name: &str) -> Option<&Object> {
        self.get(name)?.as_object()
    }

    /// Children whose names are decimal numbers (`"0"`, `"17"`), in file order,
    /// as `(number, value)`. This is how the game stores lists and sparse maps
    /// such as `heroes` (keyed by roster guid) and `battle.enemies`.
    pub fn indexed(&self) -> impl Iterator<Item = (u64, &Value)> {
        self.nodes
            .iter()
            .filter_map(|n| Some((parse_index(&n.name)?, &n.value)))
    }
}

fn parse_index(name: &str) -> Option<u64> {
    if name.is_empty() || name.len() > 19 || !name.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    name.parse().ok()
}

impl Value {
    /// Boolean value.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Integer value (also what unlisted floats and name hashes decode to).
    pub fn as_i32(&self) -> Option<i32> {
        match self {
            Value::Int(i) => Some(*i),
            _ => None,
        }
    }

    /// Float value, only if the decoder identified the field as a float.
    pub fn as_f32(&self) -> Option<f32> {
        match self {
            Value::Float(f) => Some(*f),
            _ => None,
        }
    }

    /// Float value, also accepting an integer that holds float bits. Only use
    /// this for fields known to be floats (see the module docs).
    pub fn as_f32_lenient(&self) -> Option<f32> {
        match self {
            Value::Float(f) => Some(*f),
            Value::Int(i) => Some(f32::from_bits(*i as u32)),
            _ => None,
        }
    }

    /// Text value.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    /// Child object.
    pub fn as_object(&self) -> Option<&Object> {
        match self {
            Value::Object(o) => Some(o),
            _ => None,
        }
    }

    /// Embedded file.
    pub fn as_embedded(&self) -> Option<&Document> {
        match self {
            Value::Embedded(d) => Some(d),
            _ => None,
        }
    }

    /// Integer array.
    pub fn as_int_vec(&self) -> Option<&[i32]> {
        match self {
            Value::IntVec(v) => Some(v),
            _ => None,
        }
    }

    /// Short type name for diagnostics and the redacted dump.
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Bool(_) => "bool",
            Value::TwoBool(..) => "two_bool",
            Value::Int(_) => "int",
            Value::Float(_) => "float",
            Value::Char(_) => "char",
            Value::Str(_) => "string",
            Value::IntVec(_) => "int_vec",
            Value::StrVec(_) => "string_vec",
            Value::FloatVec(_) => "float_vec",
            Value::TwoInt(..) => "two_int",
            Value::Embedded(_) => "embedded_file",
            Value::Object(_) => "object",
        }
    }
}

/// Size figures for a tree, see [`Document::stats`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TreeStats {
    /// Total number of fields (objects and leaves).
    pub fields: usize,
    /// Number of object fields.
    pub objects: usize,
    /// Number of embedded files.
    pub embedded_files: usize,
    /// Deepest nesting level (root = 1), embedded files counted as nesting.
    pub max_depth: usize,
    /// Number of text values.
    pub strings: usize,
    /// Number of fields per type name.
    pub by_type: std::collections::BTreeMap<&'static str, usize>,
}

fn collect_stats(node: &Node, depth: usize, stats: &mut TreeStats) {
    stats.fields += 1;
    stats.max_depth = stats.max_depth.max(depth);
    *stats.by_type.entry(node.value.type_name()).or_insert(0) += 1;
    match &node.value {
        Value::Object(o) => {
            stats.objects += 1;
            for child in o.nodes() {
                collect_stats(child, depth + 1, stats);
            }
        }
        Value::Embedded(d) => {
            stats.embedded_files += 1;
            collect_stats(&d.root, depth + 1, stats);
        }
        Value::Str(_) => stats.strings += 1,
        Value::StrVec(v) => stats.strings += v.len(),
        _ => {}
    }
}

impl fmt::Display for Value {
    /// Compact one-line rendering for debugging; text is printed as-is, so do
    /// not use this for anything that must be redacted.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Bool(b) => write!(f, "{b}"),
            Value::TwoBool(a, b) => write!(f, "[{a}, {b}]"),
            Value::Int(i) => write!(f, "{i}"),
            Value::Float(x) => write!(f, "{x}"),
            Value::Char(c) => write!(f, "{c:?}"),
            Value::Str(s) => write!(f, "{s:?}"),
            Value::IntVec(v) => write!(f, "{v:?}"),
            Value::StrVec(v) => write!(f, "{v:?}"),
            Value::FloatVec(v) => write!(f, "{v:?}"),
            Value::TwoInt(a, b) => write!(f, "({a}, {b})"),
            Value::Embedded(_) => write!(f, "<embedded file>"),
            Value::Object(o) => write!(f, "<object with {} fields>", o.len()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf(name: &str, value: Value) -> Node {
        Node {
            name: name.to_owned(),
            value,
        }
    }

    fn sample() -> Document {
        Document::new(
            0x6458_0000,
            SaveFormat::Dson,
            leaf(
                "base_root",
                Value::Object(Object {
                    nodes: vec![
                        leaf("a", Value::Int(1)),
                        leaf("dup", Value::Int(2)),
                        leaf("dup", Value::Int(3)),
                        leaf(
                            "inner",
                            Value::Object(Object {
                                nodes: vec![
                                    leaf("7", Value::Bool(true)),
                                    leaf("x", Value::Int(0x4120_0000)),
                                    leaf("2", Value::Float(1.5)),
                                ],
                            }),
                        ),
                    ],
                }),
            ),
        )
    }

    #[test]
    fn build_is_the_upper_half_of_the_revision_word() {
        assert_eq!(sample().build(), Some(25688));
        let embedded = Document {
            revision: 0,
            ..sample()
        };
        assert_eq!(embedded.build(), None);
    }

    #[test]
    fn path_lookup_and_duplicates() {
        let doc = sample();
        assert_eq!(doc.get(&["a"]), Some(&Value::Int(1)));
        assert_eq!(doc.get(&["inner", "7"]), Some(&Value::Bool(true)));
        assert_eq!(doc.get(&["inner", "missing"]), None);
        assert_eq!(doc.get(&["a", "deeper"]), None);
        assert_eq!(doc.get(&[]), None);
        let dups: Vec<_> = doc.root_object().unwrap().get_all("dup").collect();
        assert_eq!(dups, [&Value::Int(2), &Value::Int(3)]);
    }

    #[test]
    fn indexed_children_keep_file_order() {
        let doc = sample();
        let inner = doc.get(&["inner"]).unwrap().as_object().unwrap();
        let keys: Vec<u64> = inner.indexed().map(|(k, _)| k).collect();
        assert_eq!(keys, [7, 2]);
    }

    #[test]
    fn lenient_float_reads_int_bits_but_strict_does_not() {
        let bits = Value::Int(0x4120_0000);
        assert_eq!(bits.as_f32(), None);
        assert_eq!(bits.as_f32_lenient(), Some(10.0));
        assert_eq!(Value::Float(2.5).as_f32_lenient(), Some(2.5));
        assert_eq!(Value::Str("x".into()).as_f32_lenient(), None);
    }

    #[test]
    fn stats_count_fields() {
        let stats = sample().stats();
        assert_eq!(stats.fields, 8);
        assert_eq!(stats.objects, 2);
        assert_eq!(stats.max_depth, 3);
        assert_eq!(stats.by_type["int"], 4);
    }
}
