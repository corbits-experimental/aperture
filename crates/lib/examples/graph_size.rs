//! What a project's graph costs: `graph_size PROJECT`. Compare with
//! `/usr/bin/time -l`: a mapped graph takes memory only while it is read.
use aperture_lib::{Aperture, Options, model::*};
fn main() -> Result<()> {
    let ap = Aperture::open(std::env::args().nth(1).expect("a project"), Options::default())?;
    ap.refresh()?;
    let t = std::time::Instant::now();
    let took = |what: &str, t: std::time::Instant| println!("{what}: {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
    let g = ap.code_graph()?;
    took("opened", t);
    let t = std::time::Instant::now();
    let links: usize = g.nodes().map(|(i, _)| g.out(i).count()).sum();
    took("walked", t);
    let t = std::time::Instant::now();
    let text: usize = g.nodes().map(|(_, n)| n.name().len() + n.qname().len() + n.path().len() + n.signature().len() + n.text().len() + n.attrs().len()).sum();
    took("read every text", t);
    println!("{} nodes, {links} links, {:.1} MB of text", g.nodes().count(), text as f64 / 1e6);
    // Of every row, whatever their order: equal for equal graphs.
    let sum = |row: String| stable_hash(row.as_bytes());
    let nodes = g.nodes().fold(0u64, |a, (_, n)| a.wrapping_add(sum(format!("{:?}", n.row()))));
    let links = g.all_edges().fold(0u64, |a, e| a.wrapping_add(sum(format!("{:?}", e.row()))));
    println!("fingerprint {nodes:016x} {links:016x}");
    Ok(())
}
