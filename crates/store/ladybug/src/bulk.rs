//! Filling a new database from files in the format it reads fastest. Rows go
//! to them as they come, so any number of them takes the same memory.

use super::*;
use parquet::arrow::ArrowWriter;
use parquet::basic::Compression;
use parquet::file::properties::WriterProperties;
use std::fs::File;

/// Rows a thread of the import takes at once.
const GROUP: usize = 60_000;

struct Sheet { path: PathBuf, to: ArrowWriter<File> }
impl Sheet {
    fn create(path: PathBuf, b: &RecordBatch) -> Result<Self> {
        let how = WriterProperties::builder().set_compression(Compression::UNCOMPRESSED).set_max_row_group_size(GROUP)
            .set_statistics_enabled(parquet::file::properties::EnabledStatistics::None).build();
        Ok(Sheet { to: ArrowWriter::try_new(File::create(&path)?, b.schema(), Some(how)).map_err(err)?, path })
    }
    fn add(sheet: &mut Option<Sheet>, path: impl FnOnce() -> PathBuf, b: RecordBatch) -> Result<()> {
        let s = match sheet { Some(s) => s, None => sheet.insert(Sheet::create(path(), &b)?) };
        s.to.write(&b).map_err(err)
    }
    fn import(self, c: &Connection, table: &str, how: &str) -> Result<()> {
        self.to.close().map_err(err)?;
        let from = self.path.to_string_lossy().replace('\\', "\\\\").replace('\'', "\\'");
        c.query(&format!("COPY {table} FROM '{from}'{how}")).map_err(err)?;
        std::fs::remove_file(&self.path)?;
        Ok(())
    }
}

pub(super) fn load(c: &Connection, dir: &Path, files: &mut dyn Iterator<Item = Batch>) -> Result<()> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir)?;
    let done = load_in(c, dir, files);
    let _ = std::fs::remove_dir_all(dir);
    done
}
fn load_in(c: &Connection, dir: &Path, files: &mut dyn Iterator<Item = Batch>) -> Result<()> {
    let of_node: Vec<&str> = NODE.iter().map(|x| x.0).collect();
    let of_link: Vec<&str> = ["src", "dst"].into_iter().chain(EDGE.iter().map(|x| x.0)).collect();
    let (mut nodes, mut links) = (None, FxHashMap::<EdgeKind, Option<Sheet>>::default());
    let (mut known, mut ends) = (FxHashSet::default(), FxHashSet::default());
    for files in files {
        let fresh: Vec<&NodeRow> = files.iter().flat_map(|f| &f.nodes).filter(|n| known.insert(n.id)).collect();
        if !fresh.is_empty() { Sheet::add(&mut nodes, || dir.join("nodes.parquet"), batch(&of_node, node_cols(&fresh))?)?; }
        // Equal links name the same file, so they come together.
        let mut seen = FxHashSet::default();
        let mut by: FxHashMap<EdgeKind, Vec<&EdgeRow>> = FxHashMap::default();
        for e in files.iter().flat_map(|f| &f.edges).filter(|e| seen.insert(*e)) {
            ends.extend([e.src, e.dst].into_iter().filter(|i| !known.contains(i)));
            by.entry(e.kind).or_default().push(e);
        }
        for (k, es) in by { Sheet::add(links.entry(k).or_default(), || dir.join(format!("{}.parquet", k.as_str())), batch(&of_link, edge_cols(&es))?)?; }
    }
    // A link can be written only between nodes that are there.
    let how = if ends.iter().all(|i| known.contains(i)) { "" } else { " (ignore_errors=true)" };
    drop((known, ends));
    if let Some(s) = nodes { s.import(c, "Node", "")?; }
    for (k, s) in links { if let Some(s) = s { s.import(c, k.as_str(), how)?; } }
    Ok(())
}
