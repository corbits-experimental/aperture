use aperture_query::check::{Checked, Col, check};
use aperture_query::syntax::{Problem, parse};
use aperture_query::words::{Endpoint, Kind, Prop, Sort, Words};
use aperture_query::{Set, Source};

fn vocabulary() -> Words {
    let mut words = Words::default();
    for (word, gives) in [
        ("edges", "assertion:edges"),
        ("files", "file"),
        ("functions", "function"),
    ] {
        words.kinds.push(Kind {
            word,
            gives,
            set: Set::from(gives, vec![], 0),
        });
    }
    for (word, target) in [
        ("source", "file"),
        ("partner", "file"),
        ("owner", "function"),
    ] {
        words.endpoints.push(Endpoint {
            word,
            target,
            of: "assertion:edges",
            rel: word,
        });
        words.props.push(Prop {
            word,
            of: &["assertion:edges"],
            from: Source::new(word, 1),
            sort: if word == "source" {
                Sort::Text
            } else {
                Sort::Endpoint(target)
            },
            old: None,
        });
    }
    for (word, sort) in [
        ("path", Sort::Path),
        ("name", Sort::Text),
        ("size", Sort::Number),
    ] {
        words.props.push(Prop {
            word,
            of: &["file"],
            from: Source::new(word, 1),
            sort,
            old: None,
        });
    }
    words
}

fn checked(src: &str) -> Result<Checked, Vec<Problem>> {
    let words = vocabulary();
    let ast = parse(src, &words).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    check(&ast, src, &words, 0)
}

#[test]
fn endpoints_compare_by_domain() {
    for condition in [
        "e.source = e.partner",
        "e.source != e.partner",
        "e.source = f",
        "e.partner != f",
        "e.owner = g",
        "e.source.name = e.partner.path",
        "f.size < e.source.size",
        "e.source.path = \"src/main.rs\"",
    ] {
        let src = format!("find edges e, files f, functions g where {condition}");
        checked(&src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    }
    for condition in [
        "e.source = \"src/main.rs\"",
        "e.partner != \"foo\"",
        "e.source like \"src/*\"",
        "e.source = 1",
        "e.source < e.partner",
        "e.partner >= e.source",
        "e.source = e.owner",
        "e.owner != e.partner",
        "e.owner = f",
        "e.source != g",
        "e.source = f.path",
        "f.name = e.source",
        "e.source = e.partner.path",
        "f.size = e.partner.name",
        "e.source.name = e.partner.size",
        "e.source.size = f.path",
    ] {
        let src = format!("find edges e, files f, functions g where {condition}");
        assert!(checked(&src).is_err(), "checker accepted {src}");
    }
}

#[test]
fn endpoint_projection_preserves_navigation() {
    let q = checked("find edges e show e.source, e.source.name, e.partner.path").unwrap();
    assert!(matches!(&q.show[0].1, Col::Near { via, .. } if via == &[Source::new("source", 1)]));
    for (i, rel, sort) in [(1, "source", Sort::Text), (2, "partner", Sort::Path)] {
        assert!(matches!(&q.show[i].1, Col::Prop { via, sort: s, .. }
            if via == &[Source::new(rel, 1)] && *s == sort));
    }
}
