use crate::db::request::ColumnMeta;

/// Swap `order[pos]` with `order[pos-1]`. No-op if pos == 0 or out of range. Returns true on success.
pub fn swap_left(order: &mut [usize], pos: usize) -> bool {
    if pos == 0 || pos >= order.len() {
        return false;
    }
    order.swap(pos - 1, pos);
    true
}

/// Swap `order[pos]` with `order[pos+1]`. No-op if out of range.
pub fn swap_right(order: &mut [usize], pos: usize) -> bool {
    if pos + 1 >= order.len() {
        return false;
    }
    order.swap(pos, pos + 1);
    true
}

/// Given a persisted ordering by column name and the current schema, return a fresh
/// ordering: keep persisted names that still exist (in persisted order), then append
/// any new columns in schema order.
pub fn reconcile(persisted: &[String], schema: &[ColumnMeta]) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::with_capacity(schema.len());
    let mut placed: std::collections::HashSet<usize> = std::collections::HashSet::new();
    for name in persisted {
        if let Some(idx) = schema.iter().position(|c| c.name == *name) {
            if placed.insert(idx) {
                out.push(idx);
            }
        }
    }
    for i in 0..schema.len() {
        if placed.insert(i) {
            out.push(i);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::request::ColumnKind;
    fn col(name: &str) -> ColumnMeta {
        ColumnMeta {
            name: name.into(),
            declared_type: "TEXT".into(),
            kind: ColumnKind::Text,
            notnull: false,
            pk_index: 0,
        }
    }
    #[test]
    fn swap_left_at_zero_is_noop() {
        let mut o = vec![0, 1, 2];
        assert!(!swap_left(&mut o, 0));
        assert_eq!(o, vec![0, 1, 2]);
    }
    #[test]
    fn swap_left_swaps() {
        let mut o = vec![0, 1, 2];
        assert!(swap_left(&mut o, 2));
        assert_eq!(o, vec![0, 2, 1]);
    }
    #[test]
    fn swap_right_at_end_is_noop() {
        let mut o = vec![0, 1, 2];
        assert!(!swap_right(&mut o, 2));
    }
    #[test]
    fn reconcile_preserves_persisted_then_appends_new() {
        let schema = vec![col("a"), col("b"), col("c"), col("d")];
        let persisted = vec!["c".into(), "a".into(), "x".into()]; // "x" no longer exists
        let order = reconcile(&persisted, &schema);
        assert_eq!(order, vec![2, 0, 1, 3]); // c, a, then b, d in schema order
    }
}
