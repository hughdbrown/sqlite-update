use crate::db::request::{RowEdit, Value};
use std::collections::HashMap;

#[derive(Debug, Default)]
pub struct DirtyMap {
    edits: HashMap<i64, HashMap<usize, Value>>,
}

impl DirtyMap {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn set(&mut self, rowid: i64, col: usize, v: Value) {
        self.edits.entry(rowid).or_default().insert(col, v);
    }
    pub fn clear_cell(&mut self, rowid: i64, col: usize) {
        if let Some(cells) = self.edits.get_mut(&rowid) {
            cells.remove(&col);
            if cells.is_empty() {
                self.edits.remove(&rowid);
            }
        }
    }
    pub fn get(&self, rowid: i64, col: usize) -> Option<&Value> {
        self.edits.get(&rowid).and_then(|c| c.get(&col))
    }
    pub fn row_is_dirty(&self, rowid: i64) -> bool {
        self.edits.contains_key(&rowid)
    }
    pub fn dirty_count(&self) -> usize {
        self.edits.len()
    }
    pub fn clear(&mut self) {
        self.edits.clear();
    }
    /// `columns` indexed by schema position.
    pub fn to_edits(&self, columns: &[String]) -> Vec<RowEdit> {
        let mut out: Vec<RowEdit> = self
            .edits
            .iter()
            .map(|(rowid, cells)| {
                let mut set: Vec<(String, Value)> = cells
                    .iter()
                    .map(|(idx, v)| (columns[*idx].clone(), v.clone()))
                    .collect();
                set.sort_by(|a, b| a.0.cmp(&b.0));
                RowEdit { rowid: *rowid, set }
            })
            .collect();
        out.sort_by_key(|e| e.rowid);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Value::*;

    #[test]
    fn set_and_get() {
        let mut m = DirtyMap::new();
        m.set(1, 0, Integer(5));
        m.set(1, 2, Text("hi".into()));
        m.set(2, 0, Null);
        assert_eq!(m.get(1, 0), Some(&Integer(5)));
        assert_eq!(m.get(1, 2), Some(&Text("hi".into())));
        assert_eq!(m.get(2, 0), Some(&Null));
        assert_eq!(m.get(3, 0), None);
        assert_eq!(m.dirty_count(), 2);
    }
    #[test]
    fn clear_cell_removes_row_when_empty() {
        let mut m = DirtyMap::new();
        m.set(1, 0, Integer(5));
        m.clear_cell(1, 0);
        assert!(!m.row_is_dirty(1));
        assert_eq!(m.dirty_count(), 0);
    }
    #[test]
    fn to_edits_emits_stable_order() {
        let mut m = DirtyMap::new();
        m.set(2, 1, Integer(1));
        m.set(1, 0, Integer(2));
        let cols = vec!["a".into(), "b".into()];
        let edits = m.to_edits(&cols);
        assert_eq!(edits[0].rowid, 1);
        assert_eq!(edits[1].rowid, 2);
        assert_eq!(edits[0].set, vec![("a".into(), Integer(2))]);
        assert_eq!(edits[1].set, vec![("b".into(), Integer(1))]);
    }
}
