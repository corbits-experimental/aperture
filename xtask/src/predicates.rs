//! Check responsibilities that Cargo dependency edges cannot express.
mod boundaries;
use std::{collections::BTreeSet, fs, path::Path};
use syn::{
    Expr, ExprCall, ExprLit, Lit,
    visit::{self, Visit},
};

#[derive(Default)]
struct Scan {
    schemas: BTreeSet<String>,
    strings: BTreeSet<String>,
    calls: BTreeSet<String>,
    modules: BTreeSet<String>,
    glob: bool,
    inline_module: bool,
}
impl Scan {
    fn tokens(&mut self, tokens: proc_macro2::TokenStream) {
        for t in tokens {
            match t {
                proc_macro2::TokenTree::Group(g) => self.tokens(g.stream()),
                proc_macro2::TokenTree::Literal(l) => {
                    if let Ok(s) = syn::parse_str::<syn::LitStr>(&l.to_string()) {
                        self.strings.insert(s.value());
                    }
                }
                proc_macro2::TokenTree::Ident(i) => {
                    self.calls.insert(i.to_string());
                }
                _ => {}
            }
        }
    }
}
impl<'a> Visit<'a> for Scan {
    fn visit_item_mod(&mut self, m: &'a syn::ItemMod) {
        if !test(&m.attrs) {
            self.inline_module |= m.content.is_some();
            visit::visit_item_mod(self, m);
        }
    }
    fn visit_item_fn(&mut self, f: &'a syn::ItemFn) {
        if !test(&f.attrs) {
            visit::visit_item_fn(self, f);
        }
    }
    fn visit_lit_str(&mut self, s: &'a syn::LitStr) {
        self.strings.insert(s.value());
    }
    fn visit_macro(&mut self, m: &'a syn::Macro) {
        self.visit_path(&m.path);
        self.tokens(m.tokens.clone());
    }
    fn visit_expr_method_call(&mut self, e: &'a syn::ExprMethodCall) {
        self.calls.insert(e.method.to_string());
        visit::visit_expr_method_call(self, e);
    }
    fn visit_use_tree(&mut self, tree: &'a syn::UseTree) {
        // Capture original names even when imported under a local alias.
        match tree {
            syn::UseTree::Path(p) => {
                self.calls.insert(p.ident.to_string());
                self.modules.insert(p.ident.to_string());
                visit::visit_use_tree(self, tree);
            }
            syn::UseTree::Glob(_) => self.glob = true,
            syn::UseTree::Name(n) => {
                self.modules.insert(n.ident.to_string());
                self.calls.insert(n.ident.to_string());
            }
            syn::UseTree::Rename(r) => {
                self.modules.insert(r.ident.to_string());
                self.calls.insert(r.ident.to_string());
            }
            _ => visit::visit_use_tree(self, tree),
        }
    }
    fn visit_path(&mut self, p: &'a syn::Path) {
        for seg in p.segments.iter().take(p.segments.len().saturating_sub(1)) {
            self.modules.insert(seg.ident.to_string());
        }
        for seg in &p.segments {
            self.calls.insert(seg.ident.to_string());
        }
        visit::visit_path(self, p);
    }
    fn visit_expr_call(&mut self, e: &'a ExprCall) {
        if let Expr::Path(p) = &*e.func
            && p.path
                .segments
                .iter()
                .rev()
                .take(2)
                .map(|s| s.ident.to_string())
                .eq(["new", "PredicateSchema"].map(String::from))
            && let Some(Expr::Lit(ExprLit {
                lit: Lit::Str(name),
                ..
            })) = e.args.first()
        {
            self.schemas.insert(name.value());
        }
        visit::visit_expr_call(self, e);
    }
}
fn test(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|a| {
        a.path().is_ident("test")
            || a.path().is_ident("cfg") && a.parse_args::<syn::Ident>().is_ok_and(|x| x == "test")
    })
}
fn scan(path: &Path, out: &mut Vec<(String, Scan)>, root: &Path) {
    let mut paths = fs::read_dir(path)
        .unwrap()
        .map(|p| p.unwrap().path())
        .collect::<Vec<_>>();
    paths.sort();
    for p in paths {
        if p.is_dir() {
            scan(&p, out, root);
        } else if p.extension().is_some_and(|e| e == "rs") {
            let syntax = syn::parse_file(&fs::read_to_string(&p).unwrap())
                .unwrap_or_else(|e| panic!("{}: {e}", p.display()));
            let mut source = Scan::default();
            source.visit_file(&syntax);
            out.push((
                p.strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/"),
                source,
            ));
        }
    }
}
fn violations(file: &str, source: &Scan, schemas: &BTreeSet<String>) -> Vec<String> {
    let mut errors = vec![];
    boundaries::check(file, source, &mut errors);
    if !file.starts_with("crates/lang/") && !file.starts_with("crates/analysis/") {
        for name in source.strings.intersection(schemas) {
            errors.push(format!(
                "hard-coded producer `{name}`; use its schema or a producer capability"
            ));
        }
    }
    for call in &source.calls {
        let owner = match call.as_str() {
            "publish_predicate" | "predicate_shards" => !matches!(
                file,
                "crates/engine/src/analyze.rs"
                    | "crates/module-api/src/batch.rs"
                    | "crates/query/src/vocabulary/derived/persistence.rs"
                    | "crates/query/src/vocabulary/incremental/storage.rs"
            ),
            "graph_revision" => !matches!(
                file,
                "crates/engine/src/analyze.rs"
                    | "crates/query/src/vocabulary/incremental/refresh.rs"
                    | "crates/query/src/vocabulary/derived/persistence.rs"
            ),
            "file_epoch" => !matches!(
                file,
                "crates/query/src/vocabulary/incremental/refresh.rs"
                    | "crates/query/src/vocabulary/derived/persistence.rs"
                    | "crates/query/src/vocabulary/derived/resident.rs"
                    | "crates/engine/src/analyze.rs"
                    | "crates/engine/src/state.rs"
            ),
            "FactKey" | "FactStore"
                if file.starts_with("crates/query/") || file.starts_with("crates/plugin-host/") =>
            {
                true
            }
            "strongly_connected" if file.contains("/vocabulary/incremental") => {
                !file.ends_with("/closure.rs")
            }
            "complete" if file.contains("/vocabulary/incremental/") => true,
            "parse" | "lex" | "Report" | "Manifest" | "PredicateBatch" | "AnalysisContext"
                if file.contains("/vocabulary/incremental") =>
            {
                true
            }
            _ => false,
        };
        if owner {
            errors.push(format!(
                "`{call}` crosses a predicate responsibility boundary"
            ));
        }
    }
    errors
}
pub(super) fn check(root: &Path, packages: &[serde_json::Value]) -> u32 {
    let mut files = vec![];
    for p in packages {
        let dir = Path::new(p["manifest_path"].as_str().unwrap()).with_file_name("src");
        if dir.starts_with(root.join("crates")) && dir.is_dir() {
            scan(&dir, &mut files, root);
        }
    }
    let schemas = files
        .iter()
        .filter(|(p, _)| p.starts_with("crates/lang/") || p.starts_with("crates/analysis/"))
        .flat_map(|(_, s)| s.schemas.iter().cloned())
        .collect::<BTreeSet<_>>();
    assert!(!schemas.is_empty(), "no producer schemas discovered");
    let mut count = 0;
    for (file, source) in files {
        for error in violations(&file, &source, &schemas) {
            eprintln!("violation: {file}: {error}");
            count += 1;
        }
    }
    count
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn derived_persistence_owns_join_storage() {
        let mut scan = Scan::default();
        scan.visit_file(
            &syn::parse_file(
                "fn f(){ files.file_epoch(g); files.graph_revision(g,epoch,progress); files.predicate_shards(s, ids); files.publish_predicate(s, rows); }",
            )
            .unwrap(),
        );
        let errors = |unit: &str| {
            violations(
                &format!("crates/query/src/vocabulary/derived/{unit}.rs"),
                &scan,
                &BTreeSet::new(),
            )
        };
        assert!(errors("persistence").is_empty());
        assert_eq!(errors("resident").len(), 3);
        assert_eq!(errors("yielding").len(), 4);
    }
    #[test]
    fn imports_and_macros_obey_the_same_boundaries() {
        let mut scan = Scan::default();
        scan.visit_file(
            &syn::parse_file(
                r#"
            use aperture_store_api::{FactStore as Cache, FactKey};
            fn compute() { wrap!(strongly_connected(graph)); }
        "#,
            )
            .unwrap(),
        );
        let errors = |unit: &str| {
            violations(
                &format!("crates/query/src/vocabulary/incremental/{unit}.rs"),
                &scan,
                &BTreeSet::new(),
            )
        };
        assert_eq!(errors("compare").len(), 3);
        assert_eq!(errors("closure").len(), 2);
    }
    #[test]
    fn detects_producer_coupling_and_storage_leaks_after_tests() {
        let mut p = Scan::default();
        p.visit_file(
            &syn::parse_file(
                r#"fn f(){PredicateSchema::new("sample.pairs","partners",&[],None);}"#,
            )
            .unwrap(),
        );
        let mut s = Scan::default();
        s.visit_file(
            &syn::parse_file(
                r##"#[cfg(test)] mod tests { fn t(){ cx.file_epoch(); } }
            fn f(){ let _=matches!(x,r#"sample.pairs"#); store
                 .predicate_shards(slot, ids); }"##,
            )
            .unwrap(),
        );
        assert_eq!(
            violations("crates/query/src/vocabulary/registry.rs", &s, &p.schemas).len(),
            2
        );
        assert_eq!(
            violations(
                "crates/query/src/vocabulary/incremental/storage.rs",
                &s,
                &p.schemas
            )
            .len(),
            1
        );
    }
}
