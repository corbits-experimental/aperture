//! Print the syntax tree of a fragment: `tree <extension>`, code on standard input.
use aperture_module_api::{LanguageModule, tree_sitter::Node};
fn show(n: Node, field: Option<&str>, src: &str, depth: usize) {
    if n.is_named() || field.is_some() {
        let t = if n.child_count() == 0 { format!(" {:?}", &src[n.byte_range()]) } else { String::new() };
        println!("{}{}{}{t}", "  ".repeat(depth), field.map(|f| format!("{f}: ")).unwrap_or_default(), n.kind());
    }
    let mut c = n.walk();
    if c.goto_first_child() { loop { show(c.node(), c.field_name(), src, depth + 1); if !c.goto_next_sibling() { break; } } }
}
fn main() {
    let ext = std::env::args().nth(1).unwrap_or("ts".into());
    let src = std::io::read_to_string(std::io::stdin()).unwrap();
    let path = format!("x.{ext}");
    let all: [&dyn LanguageModule; 4] = [&aperture_lang_typescript::TypeScript, &aperture_lang_rust::Rust, &aperture_lang_python::Python, &aperture_lang_go::Go];
    let t = all.iter().find(|m| m.matches(&path)).unwrap().parse(&path, &src).unwrap();
    show(t.root_node(), None, &src, 0);
}
