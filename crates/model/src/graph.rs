use crate::{Confidence, NodeId, ViewId};
use rustc_hash::FxHashSet;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind { #[default] File, Symbol, Comment, Package, Annotation }
impl NodeKind {
    pub const ALL: [NodeKind; 5] =
        [NodeKind::File, NodeKind::Symbol, NodeKind::Comment, NodeKind::Package, NodeKind::Annotation];
    pub fn as_str(self) -> &'static str {
        match self {
            NodeKind::File => "file", NodeKind::Symbol => "symbol", NodeKind::Comment => "comment",
            NodeKind::Package => "package", NodeKind::Annotation => "annotation",
        }
    }
    pub fn from_code(c: u8) -> Self {
        Self::ALL.get(c as usize).copied().unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EdgeKind { Contains, Documents, References, Calls, Writes, Extends, Implements, HasType, Imports }
impl EdgeKind {
    pub const ALL: [EdgeKind; 9] = {
        use EdgeKind::*;
        [Contains, Documents, References, Calls, Writes, Extends, Implements, HasType, Imports]
    };
    /// Edges that mean "this code uses that symbol".
    pub const USES: [EdgeKind; 6] = {
        use EdgeKind::*;
        [References, Calls, Writes, Extends, Implements, HasType]
    };
    pub fn as_str(self) -> &'static str {
        use EdgeKind::*;
        match self {
            Contains => "CONTAINS", Documents => "DOCUMENTS", References => "REFERENCES", Calls => "CALLS",
            Writes => "WRITES", Extends => "EXTENDS", Implements => "IMPLEMENTS", HasType => "HAS_TYPE",
            Imports => "IMPORTS",
        }
    }
    pub fn is_use(self) -> bool {
        Self::USES.contains(&self)
    }
    pub fn from_code(c: u8) -> Option<Self> {
        Self::ALL.get(c as usize).copied()
    }
}

/// One graph node. A flat row, so every backend can store it the same way.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct NodeRow {
    pub id: NodeId,
    pub kind: NodeKind,
    /// Symbol kind, comment placement, or package manager.
    pub sub: String,
    pub name: String,
    pub qname: String,
    /// File this node was derived from; empty for packages.
    pub path: String,
    pub lang: String,
    pub signature: String,
    /// Comment text, or documentation supplied by an index.
    pub text: String,
    pub start: u32,
    pub end: u32,
    pub name_start: u32,
    pub name_end: u32,
    pub line: u32,
    pub end_line: u32,
    pub exported: bool,
    /// See [`crate::DefFact::public`].
    pub public: bool,
    pub ast_hash: u64,
    pub shape_hash: u64,
    /// Bit per view that saw this node.
    pub views: u32,
    /// JSON object: metrics, aliases and module attributes.
    pub attrs: String,
}
impl NodeRow {
    pub fn seen_by(&self, v: ViewId) -> bool {
        self.views & (1 << v as u32) != 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EdgeRow {
    pub src: NodeId,
    pub dst: NodeId,
    pub kind: EdgeKind,
    /// File whose text produced this edge; it owns the edge. Shared, since a
    /// file has many edges.
    pub path: std::sync::Arc<str>,
    pub start: u32,
    pub end: u32,
    pub line: u32,
    pub view: ViewId,
    pub confidence: Confidence,
    /// False when a more certain view answers for the same source range.
    pub best: bool,
    /// Import mechanism and names, for example `type-only:Foo,Bar`.
    pub detail: String,
}

/// What one file brings into the graph; without a path, what belongs to none.
#[derive(Clone, Debug, Default)]
pub struct FileRows { pub path: String, pub nodes: Vec<NodeRow>, pub edges: Vec<EdgeRow> }

/// An atomic change to the graph.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GraphDelta {
    pub remove_nodes: Vec<NodeId>,
    pub upsert_nodes: Vec<NodeRow>,
    /// All edges owned by these files are dropped before `add_edges` is applied.
    pub replace_edges_of: Vec<String>,
    pub add_edges: Vec<EdgeRow>,
}
impl GraphDelta {
    pub fn is_empty(&self) -> bool {
        self.remove_nodes.is_empty() && self.upsert_nodes.is_empty()
            && self.replace_edges_of.is_empty() && self.add_edges.is_empty()
    }
    /// One delta with the effect of `self` followed by `next`.
    pub fn then(&mut self, next: GraphDelta) {
        let gone: FxHashSet<NodeId> = next.remove_nodes.iter().copied().collect();
        let files: FxHashSet<&str> = next.replace_edges_of.iter().map(|p| p.as_str()).collect();
        self.add_edges.retain(|e| !files.contains(&*e.path) && !gone.contains(&e.src) && !gone.contains(&e.dst));
        self.add_edges.extend(next.add_edges);
        let new: FxHashSet<NodeId> = next.upsert_nodes.iter().map(|n| n.id).collect();
        self.upsert_nodes.retain(|n| !gone.contains(&n.id) && !new.contains(&n.id));
        self.upsert_nodes.extend(next.upsert_nodes);
        self.remove_nodes.extend(next.remove_nodes);
        self.remove_nodes.sort_unstable();
        self.remove_nodes.dedup();
        self.replace_edges_of.extend(next.replace_edges_of);
        self.replace_edges_of.sort_unstable();
        self.replace_edges_of.dedup();
    }
}

/// Deduplicated directed adjacency used by the algorithms below.
pub type Adjacency = Vec<Vec<u32>>;

/// Strongly connected components, iteratively (Tarjan); deep graphs must not
/// overflow the stack. Components come out in reverse topological order.
pub fn strongly_connected(adj: &Adjacency) -> Vec<Vec<u32>> {
    let n = adj.len();
    let (mut index, mut low) = (vec![u32::MAX; n], vec![0u32; n]);
    let mut on = vec![false; n];
    let (mut stack, mut out, mut next) = (Vec::new(), Vec::new(), 0u32);
    for root in 0..n {
        if index[root] != u32::MAX {
            continue;
        }
        let mut work: Vec<(usize, usize)> = vec![(root, 0)];
        while let Some(top) = work.last_mut() {
            let (v, i) = *top;
            if i == 0 {
                index[v] = next;
                low[v] = next;
                next += 1;
                stack.push(v as u32);
                on[v] = true;
            }
            if let Some(&w) = adj[v].get(i) {
                top.1 += 1;
                let w = w as usize;
                if index[w] == u32::MAX {
                    work.push((w, 0));
                } else if on[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            work.pop();
            if let Some(&(p, _)) = work.last() {
                low[p] = low[p].min(low[v]);
            }
            if low[v] == index[v] {
                let mut comp = Vec::new();
                while let Some(w) = stack.pop() {
                    on[w as usize] = false;
                    comp.push(w);
                    if w as usize == v {
                        break;
                    }
                }
                comp.sort_unstable();
                out.push(comp);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scc_finds_cycles_and_survives_depth() {
        let adj = vec![vec![1], vec![2], vec![0], vec![0, 4], vec![]];
        let mut c = strongly_connected(&adj);
        c.sort_by_key(|x| std::cmp::Reverse(x.len()));
        assert_eq!(c[0], vec![0, 1, 2]);
        assert_eq!(c.len(), 3);
        let n = 300_000;
        let chain: Adjacency = (0..n).map(|i| if i + 1 < n { vec![i as u32 + 1] } else { vec![] }).collect();
        assert_eq!(strongly_connected(&chain).len(), n);
    }
}
