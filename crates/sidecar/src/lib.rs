//! Asks another process one question.
//!
//! One JSON request on stdin, one JSON answer on stdout, then exit. A process
//! that hangs, crashes or floods its output fails alone, and its helpers are
//! ended with it. It runs with the user's rights: callers must only start
//! commands the user has approved.

use aperture_model::*;
use serde_json::Value;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command as Process, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct Command {
    /// Shown in errors.
    pub name: String,
    pub argv: Vec<String>,
    /// Seconds.
    pub timeout: u64,
    /// The setting that allows more seconds.
    pub raise: &'static str,
    /// The longest answer that is read, in MB.
    pub output: u64,
}
fn fail(p: &Command, e: impl std::fmt::Display) -> Error { Error::backend("process", format!("{}: {e}", p.name)) }

/// How often a wait looks whether anyone still needs the answer.
const LOOK: Duration = Duration::from_millis(50);
impl Command { fn late(&self, what: &str) -> Error { fail(self, format!("{what} within {} s; `{}` allows more", self.timeout, self.raise)) } }

/// Send one JSON value to a command, wait for one back, and clean up.
pub fn call(root: &Path, p: &Command, req: &Value, progress: &Progress) -> Result<Value> {
    progress.check()?;
    let (prog, args) = p.argv.split_first().ok_or_else(|| fail(p, "no command"))?;
    let mut child = Process::new(prog).args(args).current_dir(root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0).spawn().map_err(|e| fail(p, format!("cannot start: {e}")))?;
    let most = p.output << 20;
    let body = serde_json::to_vec(req).map_err(|e| fail(p, e))?;
    let mut stdin = child.stdin.take().unwrap();
    std::thread::spawn(move || { let _ = stdin.write_all(&body); });
    let read = |r: Box<dyn Read + Send>, cap: u64| { let (tx, rx) = mpsc::channel(); std::thread::spawn(move || { let mut b = Vec::new(); let _ = r.take(cap + 1).read_to_end(&mut b); let _ = tx.send(b); }); rx };
    let out = read(Box::new(child.stdout.take().unwrap()), most);
    let errs = read(Box::new(child.stderr.take().unwrap()), 1 << 20);
    let end = Instant::now() + Duration::from_secs(p.timeout.max(1));
    let got = loop { match out.recv_timeout(LOOK.min(end.saturating_duration_since(Instant::now()))) { Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() < end && !progress.over() => {} r => break r } };
    let mut status = None;
    if got.as_ref().is_ok_and(|b| b.len() as u64 <= most) {
        while Instant::now() < end && !progress.over() { status = child.try_wait().map_err(|e| fail(p, e))?; if status.is_some() { break; } std::thread::sleep(Duration::from_millis(2)); }
    }
    // Also ends helpers the plugin may have left behind.
    unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL); }
    let _ = child.wait();
    progress.check()?;
    let bytes = got.map_err(|_| p.late("no answer"))?;
    if bytes.len() as u64 > most { return Err(fail(p, format!("its answer is larger than {} MB", p.output))); }
    let why = || { let e = errs.recv_timeout(Duration::from_millis(200)).unwrap_or_default(); let s = String::from_utf8_lossy(&e); let t: Vec<&str> = s.trim().lines().rev().take(3).collect(); t.into_iter().rev().collect::<Vec<_>>().join(" | ") };
    let status = status.ok_or_else(|| p.late("it did not exit"))?;
    if !status.success() { return Err(fail(p, format!("{status}: {}", why()))); }
    let v: Value = serde_json::from_slice(&bytes).map_err(|e| fail(p, format!("answer is not JSON: {e}")))?;
    if let Some(e) = v.get("error") { return Err(fail(p, e.as_str().unwrap_or("unknown error"))); }
    Ok(v)
}

/// Run a command to its end, for its effect on files.
pub fn run(root: &Path, p: &Command, progress: &Progress) -> Result<()> {
    progress.check()?;
    let (prog, args) = p.argv.split_first().ok_or_else(|| fail(p, "no command"))?;
    let mut child = Process::new(prog).args(args).current_dir(root).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).process_group(0).spawn().map_err(|e| fail(p, format!("cannot start: {e}")))?;
    let mut err = child.stderr.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        // Only the end matters, but all of it must be read.
        let (mut tail, mut b) = (Vec::new(), [0u8; 8192]);
        while let Ok(n @ 1..) = err.read(&mut b) { tail.extend_from_slice(&b[..n]); let cut = tail.len().saturating_sub(16 << 10); tail.drain(..cut); }
        let _ = tx.send(tail);
    });
    let end = Instant::now() + Duration::from_secs(p.timeout.max(1));
    let status = loop {
        match child.try_wait() { Ok(None) if Instant::now() < end && !progress.over() => std::thread::sleep(Duration::from_millis(20)), Ok(s) => break s, Err(e) => return Err(fail(p, e)) }
    };
    unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL); }
    let _ = child.wait();
    progress.check()?;
    let Some(status) = status else { return Err(p.late("it did not finish")) };
    if status.success() { return Ok(()); }
    let e = rx.recv_timeout(Duration::from_millis(500)).unwrap_or_default();
    let s = String::from_utf8_lossy(&e);
    let t: Vec<&str> = s.trim().lines().rev().take(3).collect();
    Err(fail(p, format!("{status}: {}", t.into_iter().rev().collect::<Vec<_>>().join(" | "))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn sh(s: &str, t: u64) -> Result<Value> { call(Path::new("/"), &Command { name: "t".into(), argv: vec!["sh".into(), "-c".into(), s.into()], timeout: t, raise: "t", output: 64 }, &json!({ "pad": "x".repeat(1 << 20) }), &Progress::default()) }
    #[test]
    fn contains_failures() {
        assert_eq!(sh("cat >/dev/null; echo '{\"ok\":1}'", 5).unwrap()["ok"], 1);
        assert_eq!(sh("echo '{\"ok\":1}'", 5).unwrap()["ok"], 1, "may ignore its input");
        assert!(sh("echo oops >&2; exit 3", 5).unwrap_err().to_string().contains("oops"));
        assert!(sh("echo nope", 5).unwrap_err().to_string().contains("not JSON"));
        let t = Instant::now();
        assert!(sh("sleep 20 & sleep 20", 1).unwrap_err().to_string().contains("within"));
        assert!(sh("exec >&-; sleep 20", 1).unwrap_err().to_string().contains("exit"));
        assert!(sh("yes", 5).is_err(), "endless output");
        assert!(t.elapsed().as_secs() < 9);
        let go = |s: &str, t, stop: &Progress| run(Path::new("/"), &Command { name: "t".into(), argv: vec!["sh".into(), "-c".into(), s.into()], timeout: t, raise: "t", output: 64 }, stop).map_err(|e| e.to_string());
        let stop = Progress::default();
        go("yes | head -c 300000 >&2", 5, &stop).unwrap();
        assert!(go("echo why >&2; exit 2", 5, &stop).unwrap_err().contains("why"));
        assert!(go("sleep 20 & sleep 20", 1, &stop).unwrap_err().contains("within"));
        let t = Instant::now();
        std::thread::scope(|s| { s.spawn(|| { std::thread::sleep(Duration::from_millis(200)); stop.stop(); }); assert!(go("sleep 20", 30, &stop).unwrap_err().contains("stopped")); });
        assert!(t.elapsed().as_secs() < 5 && go("true", 5, &stop).is_err());
        let (t, p) = (Instant::now(), Progress::default().within(1, "enough"));
        let e = call(Path::new("/"), &Command { name: "t".into(), argv: vec!["sleep".into(), "20".into()], timeout: 30, raise: "t", output: 1 }, &json!({}), &p).unwrap_err().to_string();
        assert!(e.contains("enough") && t.elapsed().as_secs() < 5, "{e}");
        assert!(call(Path::new("/"), &Command { name: "x".into(), argv: vec!["/no/such".into()], timeout: 1, raise: "t", output: 64 }, &json!({}), &Progress::default()).is_err());
    }
}
