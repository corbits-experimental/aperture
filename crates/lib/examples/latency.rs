//! How long answers take on a project that stays open, and how soon an edit
//! can be asked about: `latency COPY FILE [ROUNDS]`. It appends a function to
//! FILE and puts the file back, so give it a copy of a project.
use aperture_lib::{Aperture, Options, model::*};
use std::time::Instant;

fn main() -> Result<()> {
    let mut a = std::env::args().skip(1);
    let (root, file) = (std::path::PathBuf::from(a.next().expect("a copy of a project")), a.next().expect("a file in it"));
    let rounds: usize = a.next().map_or(20, |n| n.parse().unwrap());
    let ap = Aperture::open(&root, Options::default())?;
    let t = Instant::now();
    let st = ap.refresh()?;
    println!("{} files, first refresh {} ms", st.files, t.elapsed().as_millis());
    ap.stay();
    ap.watch_files()?;
    ap.refresh()?;
    ap.code_graph()?;
    let (path, was) = (root.join(&file), std::fs::read_to_string(root.join(&file))?);
    let mut took: std::collections::BTreeMap<&str, Vec<f64>> = Default::default();
    for i in 0..=rounds {
        let mut keep = |n, ms: f64| if i > 0 { took.entry(n).or_default().push(ms) };
        let t = Instant::now(); ap.refresh()?; keep("nothing changed", ms(t));
        std::fs::write(&path, added(&was, &file, i))?;
        let t = Instant::now(); let st = ap.refresh()?; keep("edit", ms(t));
        for (n, x) in st.phases { keep(n, x as f64); }
        let t = Instant::now(); ap.outline(&file)?; keep("outline", ms(t));
    }
    std::fs::write(&path, was)?;
    ap.refresh()?;
    for (n, mut v) in took { v.sort_by(f64::total_cmp); println!("{n:16} median {:7.1} ms   p95 {:7.1}", v[v.len() / 2], v[v.len() * 95 / 100]); }
    Ok(())
}
fn ms(t: Instant) -> f64 { t.elapsed().as_secs_f64() * 1000.0 }
fn added(was: &str, file: &str, i: usize) -> String {
    match file.rsplit('.').next().unwrap() {
        "py" => format!("{was}\ndef added_{i}():\n    return {i}\n"),
        "rs" => format!("{was}\nfn added_{i}() -> u32 {{ {i} }}\n"),
        "go" => format!("{was}\nfunc added_{i}() int {{ return {i} }}\n"),
        _ => format!("{was}\nfunction added_{i}() {{ return {i}; }}\n"),
    }
}
