//! Print both graphs of a fragment: `show <extension>`, code on standard input.
//! With two byte offsets, how a value gets from the place at one to the other.
use aperture_analysis_flow::*;
use aperture_module_api::LanguageModule;
fn main() {
    let ext = std::env::args().nth(1).unwrap_or("ts".into());
    let src = std::io::read_to_string(std::io::stdin()).unwrap();
    let path = format!("x.{ext}");
    let all: [&dyn LanguageModule; 4] = [&aperture_lang_typescript::TypeScript, &aperture_lang_rust::Rust, &aperture_lang_python::Python, &aperture_lang_go::Go];
    let f = analyze_file(*all.iter().find(|m| m.matches(&path)).unwrap(), &path, &src).unwrap();
    let text = |s: aperture_model::Span| s.text(&src).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(40).collect::<String>();
    let at: Vec<u32> = std::env::args().skip(2).filter_map(|a| a.parse().ok()).collect();
    if let [a, b] = at[..] {
        let small = |x: u32| f.places().filter(|(_, p)| p.span.start == x).map(|(_, p)| p.span).min_by_key(|s| s.end.abs_diff(x + std::env::var("LEN").map_or(1, |l| l.parse().unwrap()))).unwrap();
        println!("`{}` to `{}`", text(small(a)), text(small(b)));
        let r = f.value_path(small(a), small(b), &[]);
        for s in r.iter().flat_map(|r| &r.steps) { let p = f.place(s.place); println!("  {:?} {}`{}` node {}", s.how, p.span.start, text(p.span), p.node); }
        println!("{:?}", r.map(|r| (r.certain, r.inside)));
        return;
    }
    for (i, g) in f.functions.iter().enumerate() {
        println!("function {i} {:?}, parameters {:?}, results {:?}", text(g.span), g.parameters, g.results.iter().map(|r| (text(f.place(r.0).span), r.1)).collect::<Vec<_>>());
        for n in g.nodes.clone() {
            let x = f.nodes[n as usize];
            let to: Vec<String> = f.after(n).iter().map(|e| format!("{}{}", e.to, if e.certain { "" } else { "?" })).collect();
            println!("  {n:3} {:?} `{}` -> {}", x.kind, text(x.span), to.join(" "));
        }
    }
    println!("values");
    for (p, x) in f.places() {
        for (to, how, sure) in f.flows(p) { let y = f.place(to); println!("  {}`{}` -> {}`{}` {how:?}{}", x.span.start, text(x.span), y.span.start, text(y.span), if sure { "" } else { "?" }); }
    }
    println!("gaps {:?}", f.gaps);
}
