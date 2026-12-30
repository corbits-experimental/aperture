//! History through the `git` program.
//!
//! Using Git itself keeps rename detection, mailmap, alternates and partial
//! clones exactly right. Repository configuration is untrusted: options that
//! could run other programs are switched off on every call.

use aperture_model::*;
use aperture_store_api::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

type Sizes = Vec<Vec<LineCount>>;
pub struct Git { root: PathBuf, prefix: String, /// The last answer of `line_history`, which is slow and, for a commit,
    /// always the same.
    sizes: Mutex<Option<(String, usize, Sizes)>> }
fn err(e: impl std::fmt::Display) -> Error { Error::backend("git", e) }

impl Git {
    /// None when `root` is not inside a work tree or Git is missing.
    pub fn open(root: &Path) -> Option<Self> {
        let mut g = Git { root: root.into(), prefix: String::new(), sizes: Mutex::new(None) };
        let p = g.run(&["rev-parse", "--show-prefix"]).ok()?;
        g.prefix = String::from_utf8(p).ok()?.trim_end_matches('\n').to_string();
        Some(g)
    }
    fn cmd(&self) -> Command {
        let mut c = Command::new("git");
        c.current_dir(&self.root).env("GIT_OPTIONAL_LOCKS", "0").env("GIT_TERMINAL_PROMPT", "0").env("LC_ALL", "C")
            .args(["--no-pager", "-c", "core.fsmonitor=false", "-c", "core.quotepath=false", "-c", "log.showSignature=false", "-c", "protocol.allow=never", "-c", "diff.external="])
            .stdin(Stdio::null());
        c
    }
    fn run(&self, args: &[&str]) -> Result<Vec<u8>> {
        let o = self.cmd().args(args).output().map_err(err)?;
        if o.status.success() { Ok(o.stdout) } else { Err(err(String::from_utf8_lossy(&o.stderr).trim())) }
    }
    /// Resolve a revision to a commit id, refusing anything option-like.
    fn commit(&self, rev: &str) -> Result<String> {
        if rev.starts_with('-') || rev.is_empty() { return Err(Error::invalid(format!("bad revision `{rev}`"))); }
        let o = self.run(&["rev-parse", "--verify", "--quiet", "--end-of-options", &format!("{rev}^{{commit}}")]).map_err(|_| Error::not_found(format!("revision {rev}")))?;
        Ok(String::from_utf8_lossy(&o).trim().to_string())
    }
    /// Paths are reported relative to the project, which may be a subdirectory.
    fn local(&self, p: &str) -> Option<String> { p.strip_prefix(&self.prefix).map(String::from) }

    /// `main` follows the main line alone, where a merge stands for all that it
    /// brought in.
    fn log(&self, main: bool, args: &[&str]) -> Result<Vec<CommitChanges>> {
        let base = ["log", if main { "--first-parent" } else { "--date-order" }, if main { "-m" } else { "-c" }, "--raw", "--no-abbrev", "-z", "-M", "--no-ext-diff", "--no-textconv", "--format=%x01%H%x02%aN%x02%ct%x02%P%x02%s%x03"];
        let o = self.run(&[&base, args].concat())?;
        let t = String::from_utf8_lossy(&o);
        let mut merges: Vec<(usize, String)> = vec![];
        let mut out = t.split('\u{1}').skip(1).enumerate().map(|(i, rec)| {
            let (head, rest) = rec.split_once('\u{3}').ok_or_else(|| err("unexpected log output"))?;
            let h: Vec<&str> = head.splitn(5, '\u{2}').collect();
            if h.len() != 5 { return Err(err("unexpected log output")); }
            if let Some(p) = h[3].split(' ').nth(1) { merges.push((i, p.into())); }
            Ok(CommitChanges { commit: Commit { id: h[0].into(), author: h[1].into(), time: h[2].parse().unwrap_or(0), summary: h[4].into() }, merge: h[3].contains(' '), changes: self.raw(rest) })
        }).collect::<Result<Vec<_>>>()?;
        if main { self.name_merges(&mut out, &merges)?; }
        Ok(out)
    }
    /// A merge stands for the work it brought in: credit whoever wrote that,
    /// not whoever pressed the button, and use the title of the request where
    /// a forge put it below its own standard line.
    fn name_merges(&self, log: &mut [CommitChanges], merges: &[(usize, String)]) -> Result<()> {
        if merges.is_empty() { return Ok(()); }
        let ask: String = merges.iter().flat_map(|(i, p)| [log[*i].commit.id.as_str(), "\n", p, "\n"]).collect();
        let o = self.feed(&["log", "--no-walk=unsorted", "--stdin", "-z", "--format=%H%x02%aN%x02%b"], ask)?;
        let t = String::from_utf8_lossy(&o);
        let by: std::collections::HashMap<&str, (&str, &str)> = t.split('\0').filter_map(|r| { let (id, r) = r.trim_start_matches('\n').split_once('\u{2}')?; Some((id, r.split_once('\u{2}')?)) }).collect();
        for (i, p) in merges {
            let c = &mut log[*i].commit;
            if let Some((a, _)) = by.get(p.as_str()) { c.author = a.to_string(); }
            let Some((_, body)) = by.get(c.id.as_str()) else { continue };
            let Some(title) = body.lines().next().map(str::trim).filter(|l| !l.is_empty()) else { continue };
            if let Some(n) = c.summary.strip_prefix("Merge pull request #").and_then(|r| r.split(' ').next()) { c.summary = format!("{title} (#{n})"); }
            else if c.summary.starts_with("Merge branch '") && body.contains("\nSee merge request ") { c.summary = title.into(); }
        }
        Ok(())
    }
    fn feed(&self, args: &[&str], input: String) -> Result<Vec<u8>> {
        let mut c = self.cmd().args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(err)?;
        let mut w = c.stdin.take().unwrap();
        // Write from another thread: both pipes can fill up.
        let h = std::thread::spawn(move || { let _ = w.write_all(input.as_bytes()); });
        let o = c.wait_with_output().map_err(err)?;
        let _ = h.join();
        if o.status.success() { Ok(o.stdout) } else { Err(err(String::from_utf8_lossy(&o.stderr).trim())) }
    }
    fn compare(&self, args: &[&str], from: &str, to: Option<&str>) -> Result<Vec<u8>> {
        let a = self.commit(from)?;
        let b = to.map(|t| self.commit(t)).transpose()?;
        let mut v = vec!["diff", "-M", "--no-ext-diff", "--no-textconv"];
        v.extend(args);
        v.push(&a);
        v.extend(b.as_deref());
        v.push("--");
        self.run(&v)
    }
    fn raw(&self, s: &str) -> Vec<FileChange> {
        let mut out = Vec::new();
        let mut it = s.split('\0').map(|x| x.trim_start_matches('\n')).filter(|x| !x.is_empty());
        while let Some(m) = it.next() {
            let Some(m) = m.strip_prefix(':') else { continue };
            // A merge has the mode and the blob of the file in every parent.
            let more = m.len() - m.trim_start_matches(':').len();
            if more > 0 {
                let (f, Some(p)) = (m[more..].split(' ').collect::<Vec<_>>(), it.next()) else { break };
                let n = more + 1;
                let blobs: Vec<Option<BlobId>> = (0..=n).filter_map(|i| Some(BlobId::from_hex(f.get(n + 1 + i)?).filter(|b| b.0 != [0; 20] && f[i] != "160000"))).collect();
                let Some((new, old)) = blobs.split_last().filter(|b| b.1.len() == n && !b.1.contains(b.0)) else { continue };
                let kind = if new.is_none() { ChangeKind::Deleted } else if old.iter().all(|o| o.is_none()) { ChangeKind::Added } else { ChangeKind::Modified };
                if let Some(path) = self.local(p) { out.push(FileChange { kind, path, old_path: None, old_blob: old[0], new_blob: *new, others: old[1..].iter().flatten().copied().collect() }); }
                continue;
            }
            let f: Vec<&str> = m.split(' ').collect();
            let Some(p) = it.next() else { break };
            if f.len() < 5 { continue; }
            let two = f[4].starts_with(['R', 'C']);
            let p2 = if two { it.next() } else { None };
            // Submodules have no blob.
            let id = |mode: &str, h: &str| if mode == "160000" { None } else { BlobId::from_hex(h).filter(|b| b.0 != [0; 20]) };
            let (old, new) = (id(f[0], f[2]), id(f[1], f[3]));
            let (path, old_path) = match p2 { Some(n) => (self.local(n), self.local(p)), None => (self.local(p), None) };
            let kind = match f[4].as_bytes()[0] { b'A' | b'C' => ChangeKind::Added, b'D' => ChangeKind::Deleted, b'R' => ChangeKind::Renamed, _ => ChangeKind::Modified };
            match (path, old_path) {
                (Some(path), Some(o)) if kind == ChangeKind::Renamed => out.push(FileChange { kind, path, old_path: Some(o), old_blob: old, new_blob: new, others: vec![] }),
                // Renamed into the project from outside it.
                (Some(path), _) => out.push(FileChange { kind: if kind == ChangeKind::Renamed { ChangeKind::Added } else { kind }, path, old_path: None, old_blob: if matches!(kind, ChangeKind::Renamed | ChangeKind::Added) { None } else { old }, new_blob: new, others: vec![] }),
                (None, Some(o)) => out.push(FileChange { kind: ChangeKind::Deleted, path: o, old_path: None, old_blob: old, new_blob: None, others: vec![] }),
                _ => {}
            }
        }
        out
    }
}

/// Names with quotes, tabs or line breaks are written like C strings.
fn unquote(p: &str) -> String {
    // Git adds a tab after names with spaces.
    let p = p.strip_suffix('\t').unwrap_or(p);
    let Some(q) = p.strip_prefix('"').and_then(|p| p.strip_suffix('"')) else { return p.into() };
    let (mut out, mut it) = (vec![], q.bytes());
    while let Some(c) = it.next() {
        if c != b'\\' { out.push(c); continue; }
        out.push(match it.next() {
            Some(b't') => b'\t', Some(b'n') => b'\n', Some(b'r') => b'\r', Some(b'a') => 7, Some(b'b') => 8, Some(b'v') => 11, Some(b'f') => 12,
            Some(d @ b'0'..=b'3') => (d - b'0') * 64 + (it.next().unwrap_or(b'0') - b'0') * 8 + (it.next().unwrap_or(b'0') - b'0'),
            Some(x) => x, None => break,
        });
    }
    String::from_utf8_lossy(&out).into()
}

impl Vcs for Git {
    fn head(&self) -> Result<Option<String>> { Ok(self.commit("HEAD").ok()) }
    fn cut_off(&self) -> bool { self.run(&["rev-parse", "--is-shallow-repository"]).is_ok_and(|o| o.starts_with(b"true")) }
    fn position(&self, rev: &str) -> Result<i64> {
        let c = self.commit(rev)?;
        let o = self.run(&["rev-list", "--count", "--first-parent", &c])?;
        Ok(String::from_utf8_lossy(&o).trim().parse::<i64>().map_err(err)? - 1)
    }
    fn history(&self, rev: &str, limit: usize) -> Result<Vec<CommitChanges>> {
        let c = self.commit(rev)?;
        self.log(true, &[&format!("--max-count={}", limit.min(i32::MAX as usize)), &c, "--"])
    }
    fn commits(&self, rev: &str, limit: usize) -> Result<Vec<CommitChanges>> {
        let c = self.commit(rev)?;
        self.log(false, &[&format!("--max-count={}", limit.min(i32::MAX as usize)), &c, "--"])
    }
    fn file_history(&self, path: &str, limit: usize) -> Result<Vec<CommitChanges>> {
        let c = self.commit("HEAD")?;
        // A literal path: `*` or `:(` in a file name is not a pattern.
        let o = self.cmd().arg("--literal-pathspecs").args(["log", "--follow", "-c", "--raw", "--no-abbrev", "-z", "-M", "--no-ext-diff", "--no-textconv", "--format=%x01%H%x02%aN%x02%ct%x02%s%x03"])
            .arg(format!("--max-count={}", limit.min(i32::MAX as usize))).args([&c, "--", path]).output().map_err(err)?;
        if !o.status.success() { return Err(err(String::from_utf8_lossy(&o.stderr).trim())); }
        let t = String::from_utf8_lossy(&o.stdout);
        Ok(t.split('\u{1}').skip(1).filter_map(|rec| {
            let (head, rest) = rec.split_once('\u{3}')?;
            let h: Vec<&str> = head.splitn(5, '\u{2}').collect();
            Some(CommitChanges { commit: Commit { id: h[0].into(), author: h.get(1)?.to_string(), time: h.get(2)?.parse().ok()?, summary: h.get(3)?.to_string() }, merge: rest.trim_start_matches(['\0', '\n']).starts_with("::"), changes: self.raw(rest) })
        }).collect())
    }
    fn files_at(&self, rev: &str) -> Result<Vec<(String, BlobId)>> {
        let c = self.commit(rev)?;
        let o = self.run(&["ls-tree", "-r", "-z", "--full-tree", &c])?;
        Ok(String::from_utf8_lossy(&o).split('\0').filter_map(|l| {
            let (m, p) = l.split_once('\t')?;
            let f: Vec<&str> = m.split(' ').collect();
            (f[0].starts_with("100")).then(|| Some((self.local(p)?, BlobId::from_hex(f[2])?)))?
        }).collect())
    }
    fn diff(&self, from: &str, to: Option<&str>) -> Result<Vec<FileChange>> {
        Ok(self.raw(&String::from_utf8_lossy(&self.compare(&["--raw", "--no-abbrev", "-z"], from, to)?)))
    }
    fn hunks(&self, from: &str, to: Option<&str>) -> Result<Vec<Hunk>> {
        let o = self.compare(&["-U0", "--no-color", "--src-prefix=a/", "--dst-prefix=b/", "--inter-hunk-context=0"], from, to)?;
        let range = |s: &str| { let (a, n) = s.split_once(',').unwrap_or((s, "1")); Some((a.parse().ok()?, n.parse().ok()?)) };
        let (mut out, mut a, mut b) = (vec![], None::<String>, None::<String>);
        // Lines still to come in the current hunk: a removed line may itself
        // look like a header.
        let (mut old, mut new) = (0u32, 0u32);
        for l in String::from_utf8_lossy(&o).split('\n') {
            if old > 0 && l.starts_with('-') { old -= 1; continue; }
            if new > 0 && l.starts_with('+') { new -= 1; continue; }
            if l.starts_with("diff --git ") { (a, b) = (None, None); }
            else if let Some(p) = l.strip_prefix("--- ") { a = unquote(p).strip_prefix("a/").and_then(|p| self.local(p)); }
            else if let Some(p) = l.strip_prefix("+++ ") { b = unquote(p).strip_prefix("b/").and_then(|p| self.local(p)); }
            else if let Some(r) = l.strip_prefix("@@ -") {
                let mut f = r.split(' ');
                let (Some(x), Some(y)) = (f.next().and_then(range), f.next().and_then(|s| range(s.trim_start_matches('+')))) else { continue };
                (old, new) = (x.1, y.1);
                if let Some(p) = b.clone().or_else(|| a.clone()) { out.push(Hunk { old_path: a.clone().unwrap_or_else(|| p.clone()), path: p, old: x, new: y }); }
            }
        }
        Ok(out)
    }
    fn line_history(&self, rev: &str, limit: usize) -> Result<Vec<Vec<LineCount>>> {
        let c = self.commit(rev)?;
        if let Some((k, l, v)) = &*self.sizes.lock().unwrap() && *k == c && *l == limit { return Ok(v.clone()); }
        let o = self.run(&["log", "--first-parent", "-m", "--numstat", "-z", "-M", "--no-ext-diff", "--no-textconv", "--format=%x01", &format!("--max-count={}", limit.min(i32::MAX as usize)), &c, "--"])?;
        let v: Sizes = String::from_utf8_lossy(&o).split('\u{1}').skip(1).map(|rec| {
            let (mut out, mut it) = (vec![], rec.split('\0').map(|x| x.trim_start_matches('\n')).filter(|x| !x.is_empty()));
            while let Some(l) = it.next() {
                let f: Vec<&str> = l.splitn(3, '\t').collect();
                if f.len() != 3 { continue; }
                // A rename is followed by both names.
                let p = if f[2].is_empty() { it.next(); it.next().unwrap_or("") } else { f[2] };
                if let Some(path) = self.local(p) { out.push(LineCount { path, added: f[0].parse().unwrap_or(0), deleted: f[1].parse().unwrap_or(0) }); }
            }
            out
        }).collect();
        *self.sizes.lock().unwrap() = Some((c, limit, v.clone()));
        Ok(v)
    }
    fn merge_base(&self, a: &str, b: &str) -> Result<String> {
        let (x, y) = (self.commit(a)?, self.commit(b)?);
        let o = self.run(&["merge-base", &x, &y]).map_err(|_| Error::invalid(format!("{a} and {b} have no common history")))?;
        Ok(String::from_utf8_lossy(&o).trim().to_string())
    }
    fn blobs(&self, ids: &[BlobId]) -> Result<Vec<Option<Vec<u8>>>> {
        if ids.is_empty() { return Ok(vec![]); }
        let mut c = self.cmd().args(["cat-file", "--batch"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(err)?;
        let mut w = c.stdin.take().unwrap();
        let req: String = ids.iter().map(|i| format!("{i}\n")).collect();
        // Write from another thread: both pipes can fill up.
        let h = std::thread::spawn(move || { let _ = w.write_all(req.as_bytes()); });
        let mut r = BufReader::new(c.stdout.take().unwrap());
        let mut out = Vec::with_capacity(ids.len());
        for _ in ids {
            let mut l = String::new();
            if r.read_line(&mut l)? == 0 { return Err(err("cat-file ended early")); }
            let f: Vec<&str> = l.trim().split(' ').collect();
            if f.len() != 3 { out.push(None); continue; }
            let mut b = vec![0; f[2].parse::<usize>().map_err(err)? + 1];
            r.read_exact(&mut b)?;
            b.pop();
            out.push((f[1] == "blob").then_some(b));
        }
        let _ = h.join();
        let _ = c.wait();
        Ok(out)
    }
    fn blame(&self, rev: Option<&str>, path: &str, lines: &[(u32, u32)], mainline: bool) -> Result<Vec<BlameLine>> {
        let ranges: Vec<String> = lines.iter().map(|(a, b)| format!("-L{a},{b}")).collect();
        let rev = rev.map(|r| self.commit(r)).transpose()?;
        let mut a = vec!["blame", "--line-porcelain", "--no-textconv"];
        if mainline { a.push("--first-parent"); }
        a.extend(ranges.iter().map(String::as_str));
        a.extend(rev.as_deref());
        a.extend(["--", path]);
        let o = self.run(&a)?;
        let mut out = Vec::new();
        let (mut commit, mut author, mut time, mut line) = (String::new(), String::new(), 0, 0);
        for l in String::from_utf8_lossy(&o).split('\n') {
            if l.starts_with('\t') { out.push(BlameLine { commit: commit.clone(), author: author.clone(), time, line }); }
            else if let Some(x) = l.strip_prefix("author ") { author = x.into(); }
            else if let Some(x) = l.strip_prefix("committer-time ") { time = x.parse().unwrap_or(0); }
            else if l.len() > 41 && l.as_bytes()[40] == b' ' && l[..40].bytes().all(|b| b.is_ascii_hexdigit()) {
                commit = l[..40].into();
                line = l.split(' ').nth(2).and_then(|x| x.parse().ok()).unwrap_or(0);
            }
        }
        Ok(out)
    }
}
