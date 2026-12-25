mod lab;
use lab::{sink, source};
mod worker;

use std::sync::mpsc;
use std::thread;

fn main() {
    let (job_tx, job_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel();
    let (stats_tx, stats_rx) = mpsc::channel();

    let handle = thread::spawn(move || worker::run(job_rx, done_tx, stats_tx));

    job_tx.send("warmup".to_string()).unwrap();
    job_tx.send(source()).unwrap();
    drop(job_tx);
    handle.join().unwrap();

    let done: Vec<String> = done_rx.iter().collect();
    let sizes: Vec<usize> = stats_rx.iter().collect();
    sink("first-done", &done[0]);
    sink("second-done", &done[1]);
    sink("job-sizes", sizes);
}
