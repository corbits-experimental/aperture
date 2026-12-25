use std::sync::mpsc::{Receiver, Sender};

pub fn run(jobs: Receiver<String>, done: Sender<String>, stats: Sender<usize>) {
    for job in jobs {
        stats.send(job.len()).unwrap();
        done.send(format!("done({})", job)).unwrap();
    }
}
