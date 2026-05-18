pub mod buttons;
pub mod grid;
pub mod header;
pub mod help;
pub mod layout;
pub mod modals;
pub mod selectors;
pub mod status;

use crate::model::app::App;
use ratatui::Frame;

pub fn render(f: &mut Frame, app: &App) {
    let r = layout::compute(f.area());
    header::render(f, r.header, app);
    selectors::render(f, r.selectors, app);
    grid::render(f, r.grid, app);
    buttons::render(f, r.buttons, app);
    status::render(f, r.status, app);
    help::render(f, r.help, app);
    modals::render(f, f.area(), app);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::request::*;
    use crate::model::app::App;
    use ratatui::{backend::TestBackend, Terminal};

    fn render_to_string(app: &App, w: u16, h: u16) -> String {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| render(f, app)).unwrap();
        let buf = t.backend().buffer().clone();
        let mut s = String::new();
        for y in 0..buf.area.height {
            for x in 0..buf.area.width {
                s.push_str(buf.cell((x, y)).unwrap().symbol());
            }
            s.push('\n');
        }
        s
    }

    fn populated() -> App {
        let mut a = App::new("/tmp/x.db".into());
        a.tables = vec!["users".into()];
        a.current_table = Some("users".into());
        a.columns = vec![
            ColumnMeta {
                name: "id".into(),
                declared_type: "INTEGER".into(),
                kind: ColumnKind::Integer,
                notnull: true,
                pk_index: 1,
            },
            ColumnMeta {
                name: "name".into(),
                declared_type: "TEXT".into(),
                kind: ColumnKind::Text,
                notnull: false,
                pk_index: 0,
            },
        ];
        a.order = vec![0, 1];
        a.selectors = vec![
            Selector {
                column: "id".into(),
                kind: ColumnKind::Integer,
                value: None,
            },
            Selector {
                column: "name".into(),
                kind: ColumnKind::Text,
                value: None,
            },
        ];
        a.rows = vec![
            Row {
                rowid: 1,
                values: vec![Value::Integer(1), Value::Text("Alice".into())],
            },
            Row {
                rowid: 2,
                values: vec![Value::Integer(2), Value::Null],
            },
        ];
        a.render_rows = 5;
        a
    }

    #[test]
    fn empty_app_renders_placeholder() {
        let out = render_to_string(&App::new("/tmp/x.db".into()), 60, 20);
        assert!(out.contains("(no table)"), "{out}");
        assert!(out.contains("0 of 0 matches"));
        assert!(out.contains("0 dirty"));
    }
    #[test]
    fn populated_app_shows_rows_and_null() {
        let out = render_to_string(&populated(), 60, 20);
        assert!(out.contains("Table: users"));
        assert!(out.contains("Alice"));
        assert!(out.contains("NULL"));
        assert!(out.contains("of 2 matches"));
    }
    #[test]
    fn dirty_count_shows_in_status() {
        let mut a = populated();
        a.dirty.set(1, 1, Value::Text("Alicia".into()));
        let out = render_to_string(&a, 60, 20);
        assert!(out.contains("1 dirty"));
        assert!(out.contains("Alicia")); // dirty value rendered
    }
}
