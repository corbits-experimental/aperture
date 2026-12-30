mod common;
use aperture_lib::{Aperture, model::*};
use common::*;
use serde_json::{Value, json};
fn query(a: &Aperture, q: &str) -> Result<Value> {
    let r = a.analyze("ask", json!({"query":q}).as_object().unwrap())?;
    let Shape::Table { rows, .. } = r.shape else {
        panic!()
    };
    Ok(json!(rows))
}
#[test]
fn structured() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    git(root, &["init", "-q"]);
    for i in 0..5 {
        write(
            root,
            &[
                ("a.ts", &format!("export const a={i};")),
                ("b.ts", &format!("export const b={i};")),
            ],
        );
        commit(root, &format!("step {i}"));
    }
    let a = Aperture::with(
        root,
        Default::default(),
        aperture_lib::modules(),
        aperture_lib::memory_stores(root),
    )
    .unwrap();
    a.refresh().unwrap();
    let ask = |q: &str| query(&a, q).unwrap_or_else(|e| panic!("{q}: {e}"));
    let expected = json!([["a.ts", "b.ts", 5], ["b.ts", "a.ts", 5]]);
    assert_eq!(
        ask(
            "find cochanges c show c.file.path, c.partner.path, c.together sort by c.file.path asc"
        ),
        expected
    );
    assert_eq!(
        ask(
            "find files f, files g where f cochanges g as c and c.together > 3 and c.likely_share > 0.5 and not c.linked show f.path, g.path, c.together sort by f.path asc"
        ),
        expected
    );
    let def = "derive strongpairs = find files f, files g where f cochanges g as c and c.together > 3 yield { source: f, target: g, frequency: c.together, witness: c };";
    assert_eq!(
        ask(&format!(
            "{def} find strongpairs p show p.source.path, p.target.path, p.frequency sort by p.source.path asc"
        )),
        expected
    );
    let proofs = ask(&format!(
        "{def} find strongpairs p show p.provenance, p.evidence, p.witness.together"
    ));
    assert_eq!(proofs[0][0]["steps"].as_object().unwrap().len(), 2);
    assert!(proofs[0][1].is_array());
    assert_eq!(proofs[0][2], 5);
    let commit = proofs[0][1][0].as_str().unwrap();
    assert_eq!(
        ask(&format!(
            "{def} find files f, files g where f strongpairs g as p and p.evidence_text like \"{commit}*\" show f.path, g.path, p.frequency sort by f.path asc"
        )),
        expected
    );
    let chain = format!(
        "{def} derive mutualpairs = find strongpairs p, strongpairs q where p.source = q.target and p.target = q.source yield {{ source: p.source, target: q.source, n: q.frequency }};"
    );
    let result = ask(&format!(
        "{chain} find mutualpairs m show m.source.path, m.target.path, m.n, m.provenance sort by m.source.path asc"
    ));
    assert_eq!(result[0][0], "a.ts");
    assert_eq!(result[0][1], "b.ts");
    assert_eq!(result[0][2], 5);
    assert_eq!(result[0][3]["steps"].as_object().unwrap().len(), 4);
    assert!(
        query(
            &a,
            &format!("{chain} find mutualpairs m at \"HEAD~1\" show m.n")
        )
        .is_err()
    );
    assert!(query(&a,"derive collisions = find files f, files g yield { source: f, detail: g.path }; find collisions c show c.detail").unwrap_err().to_string().contains("conflicting rows"));
    let merged = ask(
        "derive shared = find files f, files g yield { source: f }; find shared p show p.provenance",
    );
    let proof = &merged[0][0];
    let witnesses = proof["steps"][proof["root"].as_str().unwrap()]["witnesses"]
        .as_array()
        .unwrap();
    assert_eq!(witnesses.len(), 2);
    assert_ne!(witnesses[0]["bindings"]["g"], witnesses[1]["bindings"]["g"]);
    for q in [
        "find files f, files g where f.path = \"a.ts\" and not f cochanges g as c show c.evidence",
        "find cochanges c at \"HEAD~1\" show c.together",
        "find cochanges c where c.together > \"three\"",
    ] {
        assert!(query(&a, q).is_err(), "{q}");
    }
}

#[test]
fn compare_joined_measurements_across_reopened_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q"]);
    write(
        root,
        &[
            ("api.ts", "export const x=1,y=2;\n"),
            ("index.ts", "export {x} from './api';\n"),
        ],
    );
    commit(root, "base");
    let open = || {
        let a = Aperture::open(root, Default::default()).unwrap();
        a.refresh().unwrap();
        a
    };
    let definition = "derive exportedpairs = find files f, files g where f reexports g as r yield { source: f, target: g, volume: r.occurrences };";
    let scan = format!("{definition} find exportedpairs p show p.assertion_id, p.volume");
    let before = query(&open(), &scan).unwrap();
    assert_eq!(before[0][1], 1);
    write(
        root,
        &[(
            "index.ts",
            "export {x} from './api';\nexport {y} from './api';\n",
        )],
    );
    let compare = format!(
        "{definition} find exportedpairs p where p.volume increased since \"HEAD\" show p.assertion_id, previous(p.volume), p.volume, p.provenance"
    );
    let after = query(&open(), &compare).unwrap();
    assert_eq!(after[0][0], before[0][0]);
    assert_eq!(after[0][1], 1);
    assert_eq!(after[0][2], 2);
    assert_eq!(after[0][3]["steps"].as_object().unwrap().len(), 2);
    assert_eq!(query(&open(), &compare).unwrap(), after);
}
