use crate::app_loop::SideEffect;
use crate::model::app::{App, ButtonId, Focus};
use crate::model::column_order;

pub fn next(focus: &Focus, n_cols: usize) -> Focus {
    let f = match focus {
        Focus::TablePicker => Focus::Selector(0),
        Focus::Selector(_) => Focus::Grid { row: 0, col: 0 },
        Focus::Grid { .. } => Focus::Button(ButtonId::Save),
        Focus::Button(ButtonId::Save) => Focus::Button(ButtonId::Clear),
        Focus::Button(ButtonId::Clear) => Focus::Button(ButtonId::Exit),
        Focus::Button(ButtonId::Exit) => Focus::TablePicker,
    };
    normalize(f, n_cols)
}
pub fn prev(focus: &Focus, n_cols: usize) -> Focus {
    let f = match focus {
        Focus::TablePicker => Focus::Button(ButtonId::Exit),
        Focus::Selector(_) => Focus::TablePicker,
        Focus::Grid { .. } => Focus::Selector(0),
        Focus::Button(ButtonId::Save) => Focus::Grid { row: 0, col: 0 },
        Focus::Button(ButtonId::Clear) => Focus::Button(ButtonId::Save),
        Focus::Button(ButtonId::Exit) => Focus::Button(ButtonId::Clear),
    };
    normalize(f, n_cols)
}
fn normalize(f: Focus, n_cols: usize) -> Focus {
    match f {
        Focus::Selector(_) if n_cols == 0 => Focus::TablePicker,
        Focus::Selector(p) if p >= n_cols => Focus::Selector(n_cols.saturating_sub(1)),
        Focus::Grid { col: _, row } if n_cols == 0 => Focus::Grid { row, col: 0 },
        other => other,
    }
}

pub fn move_in_focus(app: &mut App, dx: i32, dy: i32) {
    match app.focus {
        Focus::Selector(p) => {
            let n = app.order.len();
            if n == 0 {
                return;
            }
            let new = (p as i32 + dx).clamp(0, n as i32 - 1) as usize;
            app.focus = Focus::Selector(new);
        }
        Focus::Grid { row, col } => {
            let n_cols = app.order.len();
            let n_rows = app.rows.len();
            if n_cols == 0 || n_rows == 0 {
                return;
            }
            let new_col = (col as i32 + dx).clamp(0, n_cols as i32 - 1) as usize;
            let new_row = (row as i32 + dy).clamp(0, n_rows as i32 - 1) as usize;
            app.focus = Focus::Grid {
                row: new_row,
                col: new_col,
            };
            app.render_start = clamp_render_window(app.render_start, app.render_rows, new_row);
        }
        _ => {}
    }
}

/// Returns a new `render_start` such that `target_row` is visible.
pub fn clamp_render_window(start: usize, rows: usize, target: usize) -> usize {
    if rows == 0 {
        return start;
    }
    if target < start {
        return target;
    }
    if target >= start + rows {
        return target + 1 - rows;
    }
    start
}

pub fn swap_column(app: &mut App, dir: i32, fx: &mut Vec<SideEffect>) {
    let Focus::Selector(p) = app.focus else {
        return;
    };
    let moved = if dir < 0 {
        column_order::swap_left(&mut app.order, p)
    } else {
        column_order::swap_right(&mut app.order, p)
    };
    if moved {
        app.focus = Focus::Selector(if dir < 0 { p - 1 } else { p + 1 });
        fx.push(SideEffect::ArmPersistDebounce);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clamp_does_nothing_when_visible() {
        assert_eq!(clamp_render_window(10, 5, 12), 10);
    }
    #[test]
    fn clamp_scrolls_up_when_target_above() {
        assert_eq!(clamp_render_window(10, 5, 3), 3);
    }
    #[test]
    fn clamp_scrolls_down_when_target_below() {
        assert_eq!(clamp_render_window(10, 5, 20), 16); // start = 20 + 1 - 5
    }
    #[test]
    fn clamp_zero_rows_is_noop() {
        assert_eq!(clamp_render_window(7, 0, 20), 7);
    }
}
