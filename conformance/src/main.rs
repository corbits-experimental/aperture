//! `cargo run --release -p aperture-conformance -- COMMAND [LANGUAGE…]`
//! - `table`: features by languages (the default); writes `TABLE.md`
//! - `gaps [LANGUAGE] [WORD]`: what is not right, of cases or features with WORD
//! - `ask`: ask the oracles again, after cases have changed
//! - `accept`: take today's gaps as the known ones
use aperture_conformance::*;
use std::collections::BTreeMap;

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let what = if args.is_empty() { "table".into() } else { args.remove(0) };
    let mut of: Vec<String> = args.iter().filter(|a| LANGUAGES.contains(&a.as_str())).cloned().collect();
    if of.is_empty() { of = LANGUAGES.map(String::from).to_vec(); }
    let word = args.iter().find(|a| !LANGUAGES.contains(&a.as_str()));
    if what == "ask" { std::thread::scope(|s| { for l in &of { s.spawn(move || oracles::ask(l)); } }); return; }
    let all: BTreeMap<String, _> = std::thread::scope(|s| of.iter().map(|l| (l.clone(), s.spawn(move || check(l)))).collect::<Vec<_>>().into_iter().map(|(l, h)| (l, h.join().unwrap())).collect());
    match what.as_str() {
        "table" => { let t = table(&all); print!("{t}"); if of.len() == LANGUAGES.len() { std::fs::write(cases::home().join("TABLE.md"), format!("Written by `cargo run --release -p aperture-conformance`; do not edit. `✓` all right, `~` something missing or only guessed, `✗` something wrong that is said to be certain.\n\n{t}")).unwrap(); } }
        "gaps" => for (l, (cases, checked)) in &all {
            for c in cases {
                if word.is_some_and(|w| !c.name.contains(w) && !c.feature.contains(w)) { continue }
                let bad: Vec<_> = checked.iter().filter(|x| x.expected.case == c.name && x.outcome != Outcome::Right).collect();
                if !bad.is_empty() { println!("{l} {} ({})", c.name, c.feature); for b in bad { println!("  {}", show(b)); } }
            }
        },
        "accept" => for (l, (_, checked)) in &all {
            let mut k: Vec<String> = checked.iter().filter(|c| c.outcome != Outcome::Right).map(|c| c.key()).collect(); k.sort(); k.dedup();
            println!("{l}: {} known gaps", k.len());
            std::fs::write(cases::home().join("known").join(format!("{l}.tsv")), k.join("\n") + "\n").unwrap();
        },
        x => panic!("{x}: table, gaps, ask or accept"),
    }
    for (l, (_, checked)) in &all { let n = |o| checked.iter().filter(|c| c.outcome == o).count(); eprintln!("{l}: {} facts, {} right, {} guessed right, {} missing, {} guessed wrong, {} wrong", checked.len(), n(Outcome::Right), n(Outcome::Guess), n(Outcome::Missing), n(Outcome::WrongGuess), n(Outcome::Wrong)); }
}
