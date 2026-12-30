use crate::BlobId;
use serde::{Deserialize, Serialize};

/// Half-open byte range within one blob.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}
impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Span { start: start as u32, end: end as u32 }
    }
    pub fn contains(&self, o: &Span) -> bool {
        self.start <= o.start && o.end <= self.end
    }
    pub fn overlaps(&self, o: &Span) -> bool {
        self.start < o.end && o.start < self.end
    }
    pub fn text<'a>(&self, src: &'a str) -> &'a str {
        src.get(self.start as usize..self.end as usize).unwrap_or("")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SymbolKind {
    Function, Method, Constructor, Class, Struct, Enum, EnumMember, Interface, Trait, Impl,
    TypeAlias, Constant, Variable, Field, Property, Module, Macro, Other,
    /// Of a style sheet: a rule for a class, a `--name`, and `@keyframes`.
    Selector, CustomProperty, Keyframes,
}
impl SymbolKind {
    pub const ALL: [SymbolKind; 21] = {
        use SymbolKind::*;
        [Function, Method, Constructor, Class, Struct, Enum, EnumMember, Interface, Trait, Impl,
         TypeAlias, Constant, Variable, Field, Property, Module, Macro, Other, Selector, CustomProperty, Keyframes]
    };
    pub fn as_str(self) -> &'static str {
        use SymbolKind::*;
        match self {
            Function => "function", Method => "method", Constructor => "constructor", Class => "class",
            Struct => "struct", Enum => "enum", EnumMember => "enum_member", Interface => "interface",
            Trait => "trait", Impl => "impl", TypeAlias => "type_alias", Constant => "constant",
            Variable => "variable", Field => "field", Property => "property", Module => "module",
            Macro => "macro", Other => "other",
            Selector => "selector", CustomProperty => "custom_property", Keyframes => "keyframes",
        }
    }
    pub fn from_code(c: u8) -> Self { Self::ALL.get(c as usize).copied().unwrap_or(SymbolKind::Other) }
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }
    pub fn is_callable(self) -> bool {
        matches!(self, SymbolKind::Function | SymbolKind::Method | SymbolKind::Constructor | SymbolKind::Macro)
    }
    pub fn is_type(self) -> bool {
        use SymbolKind::*;
        matches!(self, Class | Struct | Enum | Interface | Trait | TypeAlias)
    }
    pub fn is_member(self) -> bool {
        use SymbolKind::*;
        matches!(self, Method | Constructor | Field | Property | EnumMember)
    }
}

/// A definition as one syntax tree sees it. Independent of the file's path.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DefFact {
    pub name: String,
    pub kind: SymbolKind,
    pub name_span: Span,
    pub span: Span,
    pub parent: Option<u32>,
    /// Type this belongs to when it is written elsewhere (Go methods).
    pub owner: Option<String>,
    pub signature: String,
    pub params_hash: u32,
    pub exported: bool,
    /// Nothing but where it stands keeps it from other packages.
    pub public: bool,
    /// Structure with this symbol's own name, comments and whitespace removed.
    /// Drives annotation staleness and move detection.
    pub ast_hash: u64,
    /// Its very text, comments and layout as well.
    pub text_hash: u64,
    /// Structure with every identifier and literal normalized: the clone key.
    pub shape_hash: u64,
    /// MinHash of the normalized syntax fragments; empty for tiny definitions.
    pub fingerprint: Vec<u32>,
    pub nodes: u32,
    pub metrics: Vec<(String, f64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefKind { Call, Type, Read, Write, Extends, Implements }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefFact {
    pub name: u32,
    /// Interned receiver or qualifier text (`a` in `a.b`), or `NONE`.
    pub qualifier: u32,
    pub span: Span,
    pub kind: RefKind,
    pub in_def: u32,
}
pub const NONE: u32 = u32::MAX;

/// In place of an imported name: the macros of a module, all known by their
/// names alone. In place of a qualifier: what is named is a macro.
pub const MACROS: &str = "!";
/// A `HoldFact` of a file by this name holds what the file calls its package,
/// where that can differ from the name of the folder. No name can be equal.
pub const PACKAGE: &str = "package";
/// What a file defines for all others although it is a module, as in TypeScript's
/// `declare global`: a `HoldFact` of the file by this and the name.
pub const FOR_ALL: &str = "global ";
/// Before a name in what a file holds: the function whose result a test runner
/// passes to parameters of this name. In place of a qualifier: such a parameter.
pub const GIVEN: &str = "given ";
/// Held by a class that extends what a call gives, `class Box extends
/// tagged(Base)`: with `0` for that call, `1` for what is given to it, and so
/// on. A function that makes such a class holds `0`, too: `@` if that is its
/// own parameter.
pub const HERITAGE: &str = "extends ";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ImportMechanism { Static, TypeOnly, Dynamic, ReExport, Require, Mod, Use, Include }
impl ImportMechanism {
    pub fn from_code(c: u8) -> Self {
        use ImportMechanism::*;
        [Static, TypeOnly, Dynamic, ReExport, Require, Mod, Use, Include].get(c as usize).copied().unwrap_or(Static)
    }
    pub fn as_str(self) -> &'static str {
        use ImportMechanism::*;
        match self {
            Static => "static", TypeOnly => "type-only", Dynamic => "dynamic", ReExport => "re-export",
            Require => "require", Mod => "mod", Use => "use", Include => "include",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedName {
    /// Name in the target: `*` for a namespace or glob, `default` for a default.
    pub name: String,
    /// Name bound here; empty when nothing is bound (`export * from`).
    pub alias: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportFact {
    pub specifier: String,
    pub mechanism: ImportMechanism,
    pub names: Vec<ImportedName>,
    pub span: Span,
    pub in_def: Option<u32>,
    /// Re-exported to importers of this file.
    pub exported: bool,
    /// Passed on to other packages too, if they can reach this place.
    pub public: bool,
    /// Only for those who ask for it by name: `use x::*` elsewhere leaves it out.
    pub hidden: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CommentPlacement { FileHeader, LeadingDoc, Inner, Trailing, Detached }

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentFact {
    pub span: Span,
    pub placement: CommentPlacement,
    pub target: Option<u32>,
    pub text: String,
    pub markers: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FindingFact {
    pub rule: String,
    pub message: String,
    pub span: Span,
    pub in_def: Option<u32>,
}

/// What a field or a variable of the file holds, or a function gives back
/// (then `name` is empty). `holds` is `:Store` for something of the type
/// `Store`, else an expression such as `this.db`, `open()` or `Store::new()`
/// in which no local variables are left; `syntax-kit`'s `types` tells all.
/// A file has them ordered by `of` and `name`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HoldFact { /// The type or function, `NONE` for the file.
    pub of: u32, pub name: String, pub holds: String }

/// Everything one syntactic pass learns about a blob.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileFacts {
    pub lang: String,
    pub names: Vec<String>,
    pub defs: Vec<DefFact>,
    pub refs: Vec<RefFact>,
    pub imports: Vec<ImportFact>,
    /// Where imported names are written: import, position in its `names`, place.
    pub import_sites: Vec<(u32, u32, Span)>,
    /// What other files may ask of this one's names.
    pub holds: Vec<HoldFact>,
    pub comments: Vec<CommentFact>,
    pub findings: Vec<FindingFact>,
    pub line_starts: Vec<u32>,
    pub bytes: u32,
    pub parse_errors: u32,
    /// The names it says are all it offers, as `__all__` does.
    pub offers: Option<Vec<String>>,
    /// Generated or minified: present in the graph, excluded from rankings.
    pub generated: bool,
}
impl FileFacts {
    pub fn name(&self, i: u32) -> &str {
        self.names.get(i as usize).map_or("", |s| s.as_str())
    }
    /// Where an imported name is written, or the whole statement if unknown.
    pub fn import_site(&self, import: usize, name: usize) -> Span {
        self.import_sites.binary_search_by_key(&(import as u32, name as u32), |s| (s.0, s.1)).map_or(self.imports[import].span, |i| self.import_sites[i].2)
    }
    /// 1-based line containing the byte.
    /// Lines of text; the emptiness after a final line break is not one.
    pub fn lines(&self) -> u32 { self.line_starts.len() as u32 - (self.line_starts.last() == Some(&self.bytes)) as u32 }
    pub fn line_of(&self, byte: u32) -> u32 {
        line_of(&self.line_starts, byte)
    }
    pub fn qualified_name(&self, i: usize) -> String { qualified_name(i as u32, |i| { let d = &self.defs[i as usize]; (&d.name, d.parent, d.owner.as_deref()) }) }
}
/// The names around a definition and its own. `def` gives the name, the parent
/// and the owner of one.
pub fn qualified_name<'a>(i: u32, def: impl Fn(u32) -> (&'a str, Option<u32>, Option<&'a str>)) -> String {
    let (name, mut parent, mut owner) = def(i);
    let mut parts = vec![name];
    while let Some(p) = parent { let d = def(p); parts.push(d.0); parent = d.1; owner = None; }
    parts.extend(owner);
    parts.reverse();
    parts.join(".")
}
/// The smallest definition around some code.
pub fn innermost(defs: &[DefFact], s: &Span) -> Option<u32> {
    defs.iter().enumerate().filter(|(_, d)| d.span.contains(s)).min_by_key(|(_, d)| d.span.end - d.span.start).map(|(i, _)| i as u32)
}
pub fn line_of(starts: &[u32], byte: u32) -> u32 {
    starts.partition_point(|s| *s <= byte).max(1) as u32
}
pub fn line_starts(src: &str) -> Vec<u32> {
    std::iter::once(0)
        .chain(src.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i as u32 + 1))
        .collect()
}

/// A definition or reference reported by an index such as SCIP.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexedOccurrence {
    pub moniker: u32,
    pub span: Span,
    pub is_definition: bool,
    pub kind: RefKind,
    pub is_import: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexedSymbol {
    pub moniker: u32,
    pub name: String,
    pub kind: SymbolKind,
    pub documentation: String,
    pub signature: String,
    pub implements: Vec<u32>,
    pub enclosing: Option<u32>,
}
/// What an index view says about one blob.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexedFacts {
    pub view: ViewId,
    pub tool: String,
    pub monikers: Vec<String>,
    pub symbols: Vec<IndexedSymbol>,
    pub occurrences: Vec<IndexedOccurrence>,
    /// Made for an earlier version of the file and moved to where the same
    /// code is now. Good, but no longer proof.
    pub carried: bool,
}
#[derive(Clone, Debug)]
pub struct IndexedDocument {
    pub path: String,
    pub blob: BlobId,
    pub facts: IndexedFacts,
}

/// Which indexer produced a fact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ViewId { #[default] Syntax, StackGraphs, Scip }
impl ViewId {
    pub const ALL: [ViewId; 3] = [ViewId::Syntax, ViewId::StackGraphs, ViewId::Scip];
    pub fn as_str(self) -> &'static str {
        match self { ViewId::Syntax => "syntax", ViewId::StackGraphs => "stack-graphs", ViewId::Scip => "scip" }
    }
    pub fn from_code(c: u8) -> Self {
        Self::ALL.get(c as usize).copied().unwrap_or_default()
    }
}
/// Ordered from least to most certain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Confidence { #[default] Heuristic, Scoped, Exact }
impl Confidence {
    pub fn from_code(c: u8) -> Self {
        match c { 0 => Confidence::Heuristic, 1 => Confidence::Scoped, _ => Confidence::Exact }
    }
}
