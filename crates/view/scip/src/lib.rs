//! Imports SCIP indexes.
//!
//! SCIP positions are line and character in a declared encoding. They become
//! byte ranges here, against the exact source, and nowhere else.

use aperture_model::*;
use aperture_module_api::*;
use protobuf::Message;
use rustc_hash::FxHashMap;
use scip::types::{self as s, symbol_information::Kind};
use std::sync::Arc;

pub struct Scip;
impl ViewProvider for Scip {
    fn view(&self) -> ViewId { ViewId::Scip }
    fn import(&self, bytes: &[u8], source: &dyn Fn(&str) -> Option<(Arc<str>, BlobId)>) -> Result<ViewImport> {
        let index = s::Index::parse_from_bytes(bytes).map_err(|e| Error::backend("scip", e))?;
        if index.documents.is_empty() { return Err(Error::invalid("the SCIP index contains no documents")); }
        let tool = index.metadata.tool_info.as_ref().map(|t| format!("{} {}", t.name, t.version)).unwrap_or_default();
        let mut out = ViewImport::default();
        for d in &index.documents {
            let path = d.relative_path.trim_start_matches("./").to_string();
            let Some((src, blob)) = source(&path) else { out.rejected.push((path, "not in the project, or changed on disk".into())); continue };
            if !d.text.is_empty() && *d.text != *src { out.rejected.push((path, "indexed from different content".into())); continue; }
            match document(d, &src, &tool) { Ok(facts) => out.documents.push(IndexedDocument { path, blob, facts }), Err(why) => out.rejected.push((path, why)) }
        }
        Ok(out)
    }
}

fn kind(k: Kind, suffix: s::descriptor::Suffix, sig: &str) -> Option<SymbolKind> {
    use SymbolKind::*;
    use s::descriptor::Suffix;
    Some(match k {
        Kind::Function => Function, Kind::Method | Kind::StaticMethod | Kind::AbstractMethod | Kind::TraitMethod | Kind::ProtocolMethod | Kind::Getter | Kind::Setter => Method,
        Kind::Constructor => Constructor, Kind::Class => Class, Kind::Struct => Struct, Kind::Enum => Enum, Kind::EnumMember => EnumMember, Kind::Interface | Kind::Protocol => Interface,
        Kind::Trait => Trait, Kind::TypeAlias | Kind::Type | Kind::AssociatedType => TypeAlias, Kind::Constant => Constant, Kind::Variable | Kind::StaticVariable => Variable,
        Kind::Field | Kind::StaticField => Field, Kind::Property => Property, Kind::Module | Kind::Namespace | Kind::Package => Module, Kind::Macro => Macro,
        Kind::Parameter | Kind::TypeParameter | Kind::SelfParameter | Kind::ThisParameter | Kind::ParameterLabel => return None,
        // Some indexers leave the kind out; the symbol's shape still says a lot.
        _ => match suffix {
            Suffix::Type if sig.contains("interface ") => Interface, Suffix::Type if sig.contains("enum ") => Enum, Suffix::Type if sig.contains("type ") => TypeAlias, Suffix::Type => Class,
            Suffix::Method => Method, Suffix::Term => Property, Suffix::Macro => Macro, Suffix::Namespace => Module,
            _ => return None,
        },
    })
}

fn document(d: &s::Document, src: &str, tool: &str) -> std::result::Result<IndexedFacts, String> {
    let starts = line_starts(src);
    let enc = d.position_encoding.enum_value_or_default();
    // UTF-16 is what every indexer meant before the field existed.
    let utf8 = enc == s::PositionEncoding::UTF8CodeUnitOffsetFromLineStart;
    let utf32 = enc == s::PositionEncoding::UTF32CodeUnitOffsetFromLineStart;
    let at = |line: i32, ch: i32| -> Option<usize> {
        let ls = *starts.get(line as usize)? as usize;
        let text = src[ls..].split('\n').next()?;
        let mut left = ch as usize;
        for (i, c) in text.char_indices() {
            if left == 0 { return Some(ls + i); }
            let w = if utf8 { c.len_utf8() } else if utf32 { 1 } else { c.len_utf16() };
            left = left.checked_sub(w)?;
        }
        (left == 0).then_some(ls + text.len())
    };
    let mut f = IndexedFacts { view: ViewId::Scip, tool: tool.into(), ..Default::default() };
    let mut ids: FxHashMap<String, u32> = FxHashMap::default();
    let mut id = |m: &str, names: &mut Vec<String>| *ids.entry(m.to_string()).or_insert_with(|| { names.push(m.to_string()); names.len() as u32 - 1 });
    let (mut defs, mut wrong, mut bad) = (0usize, 0usize, 0usize);
    for o in &d.occurrences {
        // `local 12` symbols never leave their function.
        if o.symbol.is_empty() || o.symbol.starts_with("local ") { continue; }
        let r = match (&o.typed_range, o.range.as_slice()) {
            (Some(s::occurrence::Typed_range::SingleLineRange(r)), _) => [r.line, r.start_character, r.line, r.end_character],
            (Some(s::occurrence::Typed_range::MultiLineRange(r)), _) => [r.start_line, r.start_character, r.end_line, r.end_character],
            (_, &[l, a, b]) => [l, a, l, b],
            (_, &[l, a, m, b]) => [l, a, m, b],
            _ => { bad += 1; continue }
        };
        let (Some(a), Some(b)) = (at(r[0], r[1]), at(r[2], r[3])) else { bad += 1; continue };
        let is_definition = o.symbol_roles & s::SymbolRole::Definition as i32 != 0;
        let text = src.get(a..b).unwrap_or("");
        if is_definition && b > a && let Ok(sym) = scip::symbol::parse_symbol(&o.symbol) && let Some(last) = sym.descriptors.last() {
            defs += 1;
            if text.trim_matches(['"', '\'', '`', '#']) != last.name && !last.name.starts_with('<') && !matches!(text, "constructor" | "default" | "self" | "Self") && text.starts_with(|c: char| c.is_alphabetic()) { wrong += 1; }
        }
        // File-level definitions have an empty range at the top.
        if b <= a { continue; }
        let roles = o.symbol_roles;
        f.occurrences.push(IndexedOccurrence {
            moniker: id(&o.symbol, &mut f.monikers), span: Span::new(a, b), is_definition, is_import: roles & s::SymbolRole::Import as i32 != 0,
            kind: if roles & s::SymbolRole::WriteAccess as i32 != 0 { RefKind::Write } else { RefKind::Read },
        });
    }
    // The index has no content hash, so check that it lines up.
    let n = d.occurrences.len();
    if bad * 50 > n.max(50) || (defs >= 3 && wrong * 3 > defs) { return Err(format!("does not match this source ({wrong} of {defs} definitions misplaced, {bad} positions outside the file)")); }
    for x in &d.symbols {
        if x.symbol.starts_with("local ") { continue; }
        let Ok(p) = scip::symbol::parse_symbol(&x.symbol) else { continue };
        let Some(last) = p.descriptors.last() else { continue };
        let sig = x.signature_documentation.as_ref().map(|s| s.text.clone()).filter(|t| !t.is_empty()).or_else(|| x.documentation.first().filter(|d| d.starts_with("```")).map(|d| d.lines().filter(|l| !l.starts_with("```")).collect::<Vec<_>>().join(" "))).unwrap_or_default();
        let Some(k) = kind(x.kind.enum_value_or_default(), last.suffix.enum_value_or_default(), &sig) else { continue };
        let implements = x.relationships.iter().filter(|r| r.is_implementation).map(|r| id(&r.symbol, &mut f.monikers)).collect();
        f.symbols.push(IndexedSymbol {
            moniker: id(&x.symbol, &mut f.monikers), name: if x.display_name.is_empty() { last.name.clone() } else { x.display_name.clone() }, kind: k,
            documentation: x.documentation.iter().filter(|d| !d.starts_with("```")).cloned().collect::<Vec<_>>().join("\n"), signature: sig, implements, enclosing: None,
        });
    }
    Ok(f)
}
