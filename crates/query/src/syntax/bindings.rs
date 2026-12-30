//! Lower a bound verb into a typed assertion scan and two endpoint joins.
//! Use the parser's real scope and spans; quoted text is never rewritten.
use super::{At, C, CondX, How, P, Parser, S, SetX, word, wrong};

impl Parser<'_> {
    pub(super) fn bind_assertion(&mut self, start: At, left: S, how: How, right: S) -> P<C> {
        let How::Verb(verb, false) = how else {
            return Err(wrong(start, "`as` requires a direct predicate, not a path"));
        };
        let Some(kind) = self
            .w
            .kind(&verb)
            .filter(|k| self.w.endpoint(&[k.gives], "target").is_some())
        else {
            return Err(wrong(
                start,
                format!("`{verb}` does not declare a binary assertion"),
            ));
        };
        let at = self.here();
        let name = self.name("a name for the assertion")?;
        if self.scope.len() != 1 {
            return Err(wrong(at, "bind an assertion in the outer `where` clause"));
        }
        self.names.push(name.clone());
        self.scope[0].push(name.clone());
        self.bindings
            .push((word(at, kind.word), Some(name.clone())));
        let endpoint = |field: &str, other: S| C {
            at: start.to(at),
            x: CondX::Is(
                S {
                    at,
                    x: SetX::Around(Box::new(word(at, &name)), field.into()),
                },
                How::Same,
                other,
            ),
        };
        Ok(C {
            at: start.to(at),
            x: CondX::And(vec![endpoint("source", left), endpoint("target", right)]),
        })
    }
}

/// A binding must be guaranteed for every output row. Reject optional and
/// negated bindings instead of silently turning them into a Cartesian join.
pub(super) fn required(c: &C, at: At) -> bool {
    if matches!(&c.x,CondX::Is(S{at:site,x:SetX::Around(_,_)},How::Same,_) if site.from==at.from && site.to==at.to)
    {
        return true;
    }
    matches!(&c.x,CondX::And(v) if v.iter().any(|c|required(c,at)))
}
