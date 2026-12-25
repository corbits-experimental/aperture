//! Questions about one function's graph while it is being built.

/// Loops first, then the order between them: a node that can only run after
/// another one gets a higher number, and nodes on one loop the same. The
/// flag says that a node is on a loop.
pub(crate) fn times(n: usize, edges: &[(u32, u32)]) -> Vec<(u32, bool)> {
    let g = Graph::new(n, edges);
    // Tarjan's algorithm, without recursion. Components come out last first.
    let (mut index, mut low, mut part) = (vec![u32::MAX; n], vec![0u32; n], vec![u32::MAX; n]);
    let (mut stack, mut count, mut parts): (Vec<u32>, u32, u32) = (vec![], 0, 0);
    let mut work: Vec<(u32, u32)> = vec![];
    for s in 0..n as u32 {
        if index[s as usize] != u32::MAX { continue; }
        work.push((s, 0));
        while let Some((v, i)) = work.pop() {
            let u = v as usize;
            if i == 0 { index[u] = count; low[u] = count; count += 1; stack.push(v); }
            if let Some(w) = g.after(v).get(i as usize) {
                work.push((v, i + 1));
                if index[*w as usize] == u32::MAX { work.push((*w, 0)); } else if part[*w as usize] == u32::MAX { low[u] = low[u].min(index[*w as usize]); }
                continue;
            }
            if low[u] == index[u] {
                while let Some(w) = stack.pop() { part[w as usize] = parts; if w == v { break; } }
                parts += 1;
            }
            if let Some((up, _)) = work.last() { low[*up as usize] = low[*up as usize].min(low[u]); }
        }
    }
    let mut size = vec![0u32; parts as usize];
    for p in &part { size[*p as usize] += 1; }
    (0..n).map(|i| (parts - 1 - part[i], size[part[i] as usize] > 1 || g.after(i as u32).contains(&(i as u32)))).collect()
}
pub(crate) struct Graph { first: Vec<u32>, to: Vec<u32> }
impl Graph {
    pub fn new(n: usize, edges: &[(u32, u32)]) -> Graph {
        let mut first = vec![0u32; n + 1];
        for e in edges { first[e.0 as usize + 1] += 1; }
        for i in 0..n { first[i + 1] += first[i]; }
        let (mut next, mut to) = (first.clone(), vec![0; edges.len()]);
        for (a, b) in edges { let x = &mut next[*a as usize]; to[*x as usize] = *b; *x += 1; }
        Graph { first, to }
    }
    pub fn after(&self, n: u32) -> &[u32] { &self.to[self.first[n as usize] as usize..self.first[n as usize + 1] as usize] }
    /// What can run after `from`, itself only on a loop, without passing `not`.
    pub fn reach(&self, from: u32, not: u32) -> Vec<bool> {
        let (mut seen, mut todo) = (vec![false; self.first.len() - 1], vec![from]);
        while let Some(n) = todo.pop() { for m in self.after(n) { if *m != not && !std::mem::replace(&mut seen[*m as usize], true) { todo.push(*m); } } }
        seen
    }
}
