use crate::db::request::*;
use crate::model::dirty::DirtyMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Focus {
    TablePicker,
    Selector(usize), // index into the visible (ordered) selector row
    Grid { row: usize, col: usize },
    Button(ButtonId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonId {
    Save,
    Clear,
    Exit,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Modal {
    None,
    TablePicker { highlighted: usize },
    SavePrompt { next: SavePromptNext },
    DeleteConfirm { rowid: i64 },
    Fatal(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum SavePromptNext {
    SwitchTable(String),
    Exit,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EditMode {
    None,
    /// ROWID, NOT row index — survives re-filter / scroll.
    Cell {
        rowid: i64,
        col: usize,
        buffer: String,
        error: Option<String>,
    },
    /// `col` is the schema column index (not the display position).
    SelectorValue {
        col: usize,
        buffer: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StatusLevel {
    Info,
    Warning,
    Error,
}

pub struct App {
    pub db_path: std::path::PathBuf, // canonicalized at startup
    pub tables: Vec<String>,
    pub current_table: Option<String>,
    pub columns: Vec<ColumnMeta>,
    pub order: Vec<usize>,        // permutation of column indices
    pub selectors: Vec<Selector>, // indexed by schema column index
    pub rows: Vec<Row>,           // ALL matching rows (no paging)
    pub render_start: usize,      // first row visible in grid
    pub render_rows: usize,       // updated each frame from terminal size
    pub dirty: DirtyMap,
    pub focus: Focus,
    pub modal: Modal,
    pub edit: EditMode,
    pub epoch: u64,             // bumped on table switch
    pub latest_filter_req: u64, // discard stale FilterResult
    pub status_msg: Option<(String, StatusLevel)>,
    pub saving: bool,
}

impl App {
    pub fn new(db_path: std::path::PathBuf) -> Self {
        Self {
            db_path,
            tables: vec![],
            current_table: None,
            columns: vec![],
            order: vec![],
            selectors: vec![],
            rows: vec![],
            render_start: 0,
            render_rows: 0,
            dirty: DirtyMap::new(),
            focus: Focus::TablePicker,
            modal: Modal::None,
            edit: EditMode::None,
            epoch: 0,
            latest_filter_req: 0,
            status_msg: None,
            saving: false,
        }
    }

    pub fn cell_display(&self, row_idx: usize, col_idx: usize) -> Option<CellDisplay<'_>> {
        let row = self.rows.get(row_idx)?;
        if let Some(v) = self.dirty.get(row.rowid, col_idx) {
            return Some(CellDisplay::Dirty(v));
        }
        Some(CellDisplay::Clean(row.values.get(col_idx)?))
    }

    pub fn current_columns_in_order(&self) -> Vec<&ColumnMeta> {
        self.order
            .iter()
            .filter_map(|i| self.columns.get(*i))
            .collect()
    }
}

pub enum CellDisplay<'a> {
    Clean(&'a Value),
    Dirty(&'a Value),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::request::ColumnKind;
    fn meta(name: &str, k: ColumnKind) -> ColumnMeta {
        ColumnMeta {
            name: name.into(),
            declared_type: "".into(),
            kind: k,
            notnull: false,
            pk_index: 0,
        }
    }
    #[test]
    fn new_app_is_empty() {
        let a = App::new("/tmp/x.db".into());
        assert!(a.rows.is_empty());
        assert_eq!(a.dirty.dirty_count(), 0);
    }
    #[test]
    fn columns_in_order_respects_permutation() {
        let mut a = App::new("/tmp/x.db".into());
        a.columns = vec![
            meta("a", ColumnKind::Text),
            meta("b", ColumnKind::Text),
            meta("c", ColumnKind::Text),
        ];
        a.order = vec![2, 0, 1];
        let names: Vec<&str> = a
            .current_columns_in_order()
            .iter()
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(names, vec!["c", "a", "b"]);
    }
    #[test]
    fn cell_display_returns_dirty_when_present() {
        let mut a = App::new("/tmp/x.db".into());
        a.columns = vec![meta("a", ColumnKind::Text)];
        a.order = vec![0];
        a.rows = vec![Row {
            rowid: 7,
            values: vec![Value::Text("orig".into())],
        }];
        a.dirty.set(7, 0, Value::Text("new".into()));
        match a.cell_display(0, 0).unwrap() {
            CellDisplay::Dirty(Value::Text(s)) => assert_eq!(s, "new"),
            _ => panic!(),
        }
    }
    #[test]
    fn cell_display_returns_clean_when_not_dirty() {
        let mut a = App::new("/tmp/x.db".into());
        a.columns = vec![meta("a", ColumnKind::Text)];
        a.order = vec![0];
        a.rows = vec![Row {
            rowid: 9,
            values: vec![Value::Text("orig".into())],
        }];
        match a.cell_display(0, 0).unwrap() {
            CellDisplay::Clean(Value::Text(s)) => assert_eq!(s, "orig"),
            _ => panic!(),
        }
    }
    #[test]
    fn cell_display_out_of_range_is_none() {
        let a = App::new("/tmp/x.db".into());
        assert!(a.cell_display(0, 0).is_none());
    }
}
