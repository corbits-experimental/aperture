//! Compare persistent joins with the ordinary evaluator, including the first
//! delta after reopening and bindings omitted from the yielded key.
mod common;
use aperture_lib::{Aperture, model::Shape};
use common::write;
use serde_json::{Value, json};
use std::path::Path;

fn reopen(root: &Path) -> Aperture {
    let a = Aperture::open(root, Default::default()).unwrap();
    a.refresh().unwrap();
    a
}
fn check(a: &Aperture, q: &str, work: &str) -> Value {
    let run = |materialize: bool| {
        let params = json!({"query":q,"materialize":materialize,"explain":true});
        let r = a
            .analyze("ask", params.as_object().unwrap())
            .unwrap_or_else(|e| panic!("{q}: {e}"));
        let note = r.notes.iter().find(|n| n.starts_with("derived."));
        if materialize && !work.is_empty() {
            assert!(
                note.is_some_and(|n| n.contains(work)),
                "expected {work}: {:?}",
                r.notes
            );
        } else {
            assert!(note.is_none(), "{note:?}");
        }
        let Shape::Table { rows, .. } = r.shape else {
            panic!()
        };
        json!(rows)
    };
    let result = run(true);
    assert_eq!(result, run(false), "{q}");
    result
}

const JOIN: &str = "derive trails = find files a, files b, files c where a reexports b and b reexports c and b.lines > 1 yield { source: a, target: c, length: c.lines }; find trails t show t.source.path, t.target.path, t.length sort by t.source.path asc";
const VERIFIED: &str = "0 owners visited, verified restart";

#[test]
fn hidden_binding_and_projected_value_survive_restart_and_edits() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    write(
        root,
        &[
            ("a.ts", "export * from './b';\n"),
            ("b.ts", "export * from './c';\nexport const b=1;\n"),
            ("c.ts", "export {};\n"),
            ("d.ts", "export {};\n"),
            ("e.ts", "export {};\n"),
        ],
    );
    let first = check(&reopen(root), JOIN, "0 reused, 5 recomputed");
    assert_eq!(first, json!([["a.ts", "c.ts", 1]]));
    {
        let a = reopen(root);
        assert_eq!(check(&a, JOIN, VERIFIED), first);
        write(root, &[("c.ts", "export {};\nexport const x=1;\n")]);
        a.refresh().unwrap();
        assert_eq!(
            check(&a, JOIN, "0 shards read, 3 owners visited"),
            json!([["a.ts", "c.ts", 2]])
        );
        write(root, &[("b.ts", "export * from './c';\n")]);
        a.refresh().unwrap();
        assert_eq!(check(&a, JOIN, "4 reused, 1 recomputed"), json!([]));
    }
    write(
        root,
        &[
            ("b.ts", "export * from './d';\nexport const b=2;\n"),
            ("0.ts", "export {};\n"),
        ],
    );
    let next = check(&reopen(root), JOIN, "3 recomputed");
    assert_eq!(next, json!([["a.ts", "d.ts", 1]]));
    assert_eq!(check(&reopen(root), JOIN, VERIFIED), next);
    std::fs::remove_file(root.join("d.ts")).unwrap();
    assert_eq!(check(&reopen(root), JOIN, "5 owners visited"), json!([]));
}

#[test]
fn global_comparison_observes_new_candidates() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    write(
        root,
        &[
            ("a.ts", "export {};\n"),
            ("b.ts", "export {};\nexport const x=1;\n"),
        ],
    );
    let q = "derive equalpairs = find files a, files b where a.lines = b.lines yield { source: a, target: b }; find equalpairs p show p.source.path, p.target.path sort by p.source.path asc, p.target.path asc";
    let first = check(&reopen(root), q, "2 recomputed");
    assert_eq!(check(&reopen(root), q, VERIFIED), first);
    write(root, &[("b.ts", "export {};\n")]);
    assert_eq!(
        check(&reopen(root), q, "2 recomputed")
            .as_array()
            .unwrap()
            .len(),
        4
    );
}

#[test]
fn damaged_checkpoint_and_unsupported_projection() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    write(root, &[("a.ts", "export function run() {}\n")]);
    let q = "derive counts = find files a yield { source: a, length: a.lines }; find counts c show c.source.path, c.length";
    let first = {
        let a = reopen(root);
        let facts = &a.stores().facts;
        let keys = || {
            let set = std::cell::RefCell::new(std::collections::BTreeSet::new());
            facts
                .retain(&|key| {
                    set.borrow_mut().insert(*key);
                    true
                })
                .unwrap();
            set.into_inner()
        };
        let before = keys();
        let first = check(&a, q, "1 recomputed");
        let added: Vec<_> = keys().difference(&before).copied().collect();
        assert_eq!(added.len(), 1);
        let mut bytes = facts.get_many(&added).unwrap().pop().flatten().unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        facts.put_many(&[(added[0], bytes)]).unwrap();
        first
    };
    assert_eq!(check(&reopen(root), q, "1 recomputed"), first);
    assert_eq!(check(&reopen(root), q, VERIFIED), first);
    let unsupported = "derive metrics = find functions a yield { source: a, depth: a.complexity }; find metrics m show m.source.name, m.depth";
    check(&reopen(root), unsupported, "");
}

#[test]
fn containment_tracks_reverse_edges_and_absent_matches() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    write(
        root,
        &[
            ("a.ts", "function foo() {}\n"),
            ("b.ts", "export {};\n"),
            ("c.ts", "function bar() {}\n"),
        ],
    );
    let q = "derive membershere = find files f, functions g where g in f yield { owner: f, member: g, size: g.lines }; find membershere m show m.owner.path, m.member.name, m.size sort by m.owner.path asc";
    let first = check(&reopen(root), q, "3 recomputed");
    let a = reopen(root);
    assert_eq!(check(&a, q, VERIFIED), first);
    write(root, &[("b.ts", "function baz() {}\n")]);
    a.refresh().unwrap();
    assert_eq!(
        check(&a, q, "2 reused, 1 recomputed")
            .as_array()
            .unwrap()
            .len(),
        3
    );
    write(root, &[("a.ts", "export {};\n")]);
    a.refresh().unwrap();
    let last = check(&a, q, "1 owners visited");
    drop(a);
    assert_eq!(check(&reopen(root), q, VERIFIED), last);
}
