//! How often are data paths right? `cases` has small programs, each with a
//! `source()` and some `sink("id", …)`. `truth.txt` says which sinks the marked
//! value reached when the program ran. The rates are kept in `cases/rates.txt`;
//! `BLESS=1` writes them anew, `SHOW=typescript` prints what was wrong.
//!
//! Odd cases may be looked at to improve the analysis. The even ones say
//! whether that helped with code nobody looked at: do not tune for them, and
//! `SHOW` leaves them out.

use aperture_lib::model::*;
use std::collections::BTreeMap;
use std::path::Path;

/// What an answer calls itself, the surest first.
const SURE: [&str; 3] = ["yes", "likely", "possibly"];
/// For each sink of a case: `None` if no path is found, else how sure it is, by
/// its place in `SURE`.
fn paths(case: &Path, sinks: Vec<String>) -> Vec<Option<usize>> {
    let code: String = std::fs::read_dir(case).unwrap().filter_map(|f| std::fs::read_to_string(f.unwrap().path()).ok()).collect();
    let ap = aperture_lib::Aperture::with(case, Default::default(), aperture_lib::modules(), aperture_lib::memory_stores(case)).unwrap();
    ap.refresh().unwrap();
    sinks.into_iter().map(|id| {
        let id = if code.contains(&format!("'{id}'")) { format!("'{id}'") } else { format!("\"{id}\"") };
        let q = serde_json::json!({ "query": format!("find data path from `source()` to `sink({id}, $$$)`") });
        let Shape::Table { columns, rows } = ap.analyze("ask", q.as_object().unwrap()).unwrap().shape else { panic!() };
        let at = columns.iter().position(|c| c == "certain");
        rows.iter().map(|r| at.map_or(0, |i| SURE.iter().position(|s| r[i] == **s).unwrap())).min()
    }).collect()
}
/// Reached and found, reached and missed, not reached but found, not reached
/// and not found; and of those found, by how sure they are, all and the wrong.
#[derive(Default, Clone, Copy)]
struct Tally { hit: u32, miss: u32, wrong: u32, quiet: u32, sure: [(u32, u32); 3] }
impl Tally {
    fn add(&mut self, truth: bool, found: Option<usize>) {
        *match (truth, found.is_some()) { (true, true) => &mut self.hit, (true, false) => &mut self.miss, (false, true) => &mut self.wrong, (false, false) => &mut self.quiet } += 1;
        if let Some(i) = found { self.sure[i].0 += 1; self.sure[i].1 += !truth as u32; }
    }
    fn line(&self) -> String {
        let of = |a: u32, b: u32| if b == 0 { "-".into() } else { format!("{:.0}%", 100.0 * a as f64 / b as f64) };
        format!("found {} of {} reached ({}); {} of {} not reached were found too ({}); {}", self.hit, self.hit + self.miss, of(self.hit, self.hit + self.miss), self.wrong, self.wrong + self.quiet, of(self.wrong, self.wrong + self.quiet), SURE.iter().zip(self.sure).map(|(w, (n, bad))| format!("{w} {n}, of them wrong {bad}")).collect::<Vec<_>>().join("; "))
    }
}
#[test]
fn rates_of_data_paths() {
    let home = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases");
    let show = std::env::var("SHOW").unwrap_or_default();
    let (mut text, mut all) = (String::new(), [Tally::default(); 2]);
    for l in ["typescript", "python", "go", "rust"] {
        let Ok(truth) = std::fs::read_to_string(home.join(l).join("truth.txt")) else { continue };
        let mut cases: BTreeMap<&str, Vec<(&str, bool)>> = BTreeMap::new();
        for t in truth.lines() { let w: Vec<&str> = t.split(' ').collect(); cases.entry(w[0]).or_default().push((w[1], w[2] == "yes")); }
        let cases: Vec<_> = cases.into_iter().collect();
        let mut of = [Tally::default(); 2];
        // Four at a time.
        let done: Vec<Vec<Option<usize>>> = std::thread::scope(|s| {
            let threads: Vec<_> = (0..4).map(|n| { let (cases, home) = (&cases, &home); s.spawn(move || cases.iter().enumerate().skip(n).step_by(4).map(|(i, (c, v))| (i, paths(&home.join(l).join(c), v.iter().map(|x| x.0.to_string()).collect()))).collect::<Vec<_>>()) }).collect();
            let mut v: Vec<_> = threads.into_iter().flat_map(|t| t.join().unwrap()).collect();
            v.sort_by_key(|x| x.0);
            v.into_iter().map(|x| x.1).collect()
        });
        for (i, ((case, sinks), found)) in cases.iter().zip(done).enumerate() {
            let half = i % 2;
            for ((id, truth), f) in sinks.iter().zip(found) {
                of[half].add(*truth, f);
                all[half].add(*truth, f);
                if half == 0 && show == l && *truth != f.is_some() { println!("{l}/{case} {id}: {}", if *truth { "missed" } else if f == Some(0) { "wrong, and certain" } else { "wrong" }); }
            }
        }
        for (t, half) in of.iter().zip(["looked at", "held out"]) { text += &format!("{l}, {half}: {}\n", t.line()); }
    }
    for (t, half) in all.iter().zip(["looked at", "held out"]) { text += &format!("all, {half}: {}\n", t.line()); }
    let file = home.join("rates.txt");
    if std::env::var("BLESS").is_ok() { std::fs::write(&file, &text).unwrap(); }
    println!("{text}");
    assert_eq!(std::fs::read_to_string(&file).unwrap_or_default(), text, "the rates changed; if for the better, run with BLESS=1");
}
