//! Prints the syntax tree of a piece of code: `tree x.rs 'code'`.
use aperture_module_api::tree_sitter::Node;
fn show(n: Node, src: &str, deep: usize) {
    println!("{}{}{}{}", "  ".repeat(deep), if n.is_named() { n.kind().to_string() } else { format!("{:?}", n.kind()) }, if n.is_missing() { " MISSING" } else { "" }, if n.child_count() == 0 { format!("  {}", &src[n.byte_range()]) } else { String::new() });
    for i in 0..n.child_count() { show(n.child(i as _).unwrap(), src, deep + 1); }
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let m = aperture_lib::modules();
    let l = m.languages.iter().find(|l| l.matches(&a[1])).expect("a known extension");
    let t = l.parse(&a[1], &a[2]).unwrap();
    println!("error: {}", t.root_node().has_error());
    show(t.root_node(), &a[2], 0);
}
