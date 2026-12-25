mod lab;
use lab::{sink, source};

use std::thread;

fn main() {
    let document = source();
    let title = String::from("Quarterly plan");

    let indexer = thread::spawn(move || format!("indexed: {}", document));
    let titler = thread::spawn(move || title.to_uppercase());

    let indexed = indexer.join().expect("indexer panicked");
    let heading = titler.join().expect("titler panicked");

    sink("index-result", &indexed);
    sink("title-result", &heading);
}
