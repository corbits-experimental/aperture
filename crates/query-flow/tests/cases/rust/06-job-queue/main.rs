mod lab;
use lab::{sink, source};

use std::collections::VecDeque;

#[derive(Debug, Clone)]
struct Job {
    id: u32,
    payload: String,
}

fn main() {
    let mut queue = VecDeque::new();
    queue.push_back(Job { id: 1, payload: "rebuild-index".into() });
    queue.push_back(Job { id: 2, payload: source() });
    queue.push_back(Job { id: 3, payload: "send-digest".into() });

    if let Some(job) = queue.pop_front() {
        sink("first-job", &job);
    }

    let mut finished = Vec::new();
    while let Some(job) = queue.pop_front() {
        finished.push(job);
    }

    sink("last-payload", finished.last().map(|j| &j.payload));
    let second = finished.iter().find(|j| j.id == 2).cloned();
    sink("retry-job", second);
}
