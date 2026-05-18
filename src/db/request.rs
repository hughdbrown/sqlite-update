use std::sync::atomic::{AtomicU64, Ordering};

pub struct ReqIdGen(AtomicU64);
impl ReqIdGen {
    pub const fn new() -> Self {
        Self(AtomicU64::new(0))
    }
    pub fn next(&self) -> u64 {
        self.0.fetch_add(1, Ordering::Relaxed)
    }
}
impl Default for ReqIdGen {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnKind {
    Text,
    Integer,
    Real,
    Blob,
    Date,
    Unknown,
}
impl ColumnKind {
    pub fn is_editable(self) -> bool {
        matches!(self, Self::Text | Self::Integer | Self::Date)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ColumnMeta {
    pub name: String,
    pub declared_type: String,
    pub kind: ColumnKind,
    pub notnull: bool,
    pub pk_index: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Selector {
    pub column: String,
    pub kind: ColumnKind,
    /// Empty or whitespace-only is treated as None (no filter on this column).
    pub value: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub rowid: i64,
    pub values: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RowEdit {
    pub rowid: i64,
    pub set: Vec<(String, Value)>,
}

#[derive(Debug, PartialEq)]
pub enum DbRequest {
    ListTables {
        req_id: u64,
    },
    LoadSchema {
        req_id: u64,
        table: String,
    },
    FilterQuery {
        req_id: u64,
        epoch: u64,
        table: String,
        columns: Vec<String>,
        selectors: Vec<Selector>,
    },
    Save {
        req_id: u64,
        table: String,
        edits: Vec<RowEdit>,
    },
    Insert {
        req_id: u64,
        table: String,
        values: Vec<(String, Value)>,
    },
    Delete {
        req_id: u64,
        table: String,
        rowid: i64,
    },
    Shutdown,
}

#[derive(Debug)]
pub enum DbResponse {
    Tables {
        req_id: u64,
        tables: Vec<String>,
    },
    Schema {
        req_id: u64,
        table: String,
        columns: Vec<ColumnMeta>,
    },
    /// All rows matching the filter — full materialisation.
    FilterResult {
        req_id: u64,
        epoch: u64,
        rows: Vec<Row>,
    },
    SaveResult {
        req_id: u64,
        result: Result<(), String>,
    },
    InsertResult {
        req_id: u64,
        result: Result<i64, String>,
    },
    DeleteResult {
        req_id: u64,
        rowid: i64,
        result: Result<(), String>,
    },
    Error {
        req_id: u64,
        msg: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn req_id_gen_is_monotonic() {
        let g = ReqIdGen::new();
        assert_eq!(g.next(), 0);
        assert_eq!(g.next(), 1);
        assert_eq!(g.next(), 2);
    }
}
