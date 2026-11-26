//! The generation graph: every publish writes a generation with its parent and the generations merged into it
//! (`generation_log`). It answers "is this version already contained in mine?" and finds the common ancestor
//! for a three-way merge.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;

/// generation → its parents (previous generation and merged ones); plus the time each was written.
#[derive(Debug, Default, Clone)]
pub struct Graph {
    parents: BTreeMap<String, Vec<String>>,
    written_at: BTreeMap<String, String>,
}

impl Graph {
    /// The union of the `generation_log` tables of several copies.
    pub fn load(conns: &[&Connection]) -> rusqlite::Result<Graph> {
        let mut graph = Graph::default();
        for conn in conns {
            let mut stmt = conn.prepare("SELECT id, parent_id, merged_ids, written_at FROM generation_log")?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?;
            for row in rows {
                let (id, parent, merged, written_at) = row?;
                let mut parents: Vec<String> = parent.filter(|p| !p.is_empty()).into_iter().collect();
                if let Some(merged) = merged.filter(|m| !m.is_empty()) {
                    // Written by both versions as a JSON list of ids; anything else is ignored (never fatal).
                    parents.extend(serde_json::from_str::<Vec<String>>(&merged).unwrap_or_default());
                }
                graph.parents.insert(id.clone(), parents);
                graph.written_at.insert(id, written_at);
            }
        }
        Ok(graph)
    }

    /// `head` and everything it descends from.
    pub fn ancestors(&self, head: Option<&str>) -> BTreeSet<String> {
        let mut seen = BTreeSet::new();
        let mut stack: Vec<String> = head.map(str::to_owned).into_iter().collect();
        while let Some(g) = stack.pop() {
            if seen.insert(g.clone())
                && let Some(parents) = self.parents.get(&g)
            {
                stack.extend(parents.iter().cloned());
            }
        }
        seen
    }

    /// The most recently written common ancestor of two heads.
    pub fn common_ancestor(&self, a: Option<&str>, b: Option<&str>) -> Option<String> {
        let common: BTreeSet<String> = self.ancestors(a).intersection(&self.ancestors(b)).cloned().collect();
        common.into_iter().max_by(|x, y| {
            let tx = self.written_at.get(x).map_or("", String::as_str);
            let ty = self.written_at.get(y).map_or("", String::as_str);
            tx.cmp(ty).then_with(|| x.cmp(y))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(edges: &[(&str, &[&str], &str)]) -> Graph {
        let mut g = Graph::default();
        for (id, parents, at) in edges {
            g.parents
                .insert((*id).into(), parents.iter().map(|p| (*p).into()).collect());
            g.written_at.insert((*id).into(), (*at).into());
        }
        g
    }

    #[test]
    fn ancestors_and_common_ancestor() {
        //   g1 ── g2 ── a3
        //          └── b3 ── m4 (merges a3)
        let g = graph(&[
            ("g1", &[], "1"),
            ("g2", &["g1"], "2"),
            ("a3", &["g2"], "3"),
            ("b3", &["g2"], "4"),
            ("m4", &["b3", "a3"], "5"),
        ]);
        assert_eq!(g.ancestors(Some("a3")), ["a3", "g1", "g2"].map(String::from).into());
        assert!(g.ancestors(Some("m4")).contains("a3"));
        assert_eq!(g.common_ancestor(Some("a3"), Some("b3")).as_deref(), Some("g2"));
        assert_eq!(g.common_ancestor(Some("a3"), Some("m4")).as_deref(), Some("a3"));
        assert_eq!(g.common_ancestor(Some("a3"), Some("unknown")), None);
        assert!(g.ancestors(None).is_empty());
    }
}
