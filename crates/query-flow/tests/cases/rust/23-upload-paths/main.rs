mod lab;
use lab::{sink, source};

use std::path::{Path, PathBuf};

fn destination(root: &Path, file_name: &str) -> PathBuf {
    root.join("uploads").join(file_name)
}

fn main() {
    let file_name = format!("{}.pdf", source());
    let root = std::env::temp_dir();
    let target = destination(&root, &file_name);

    sink("target-path", &target);
    sink("extension", target.extension());
    let stem = target.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    sink("thumbnail-name", format!("{}-thumb.png", stem));
}
