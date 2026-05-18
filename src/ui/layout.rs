use ratatui::layout::{Constraint, Direction, Layout, Rect};

pub struct Layouts {
    pub header: Rect,
    pub selectors: Rect,
    pub grid: Rect,
    pub buttons: Rect,
    pub status: Rect,
    pub help: Rect,
}

pub fn compute(area: Rect) -> Layouts {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Length(4),
            Constraint::Min(1),
            Constraint::Length(3),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(area);
    Layouts {
        header: rows[0],
        selectors: rows[1],
        grid: rows[2],
        buttons: rows[3],
        status: rows[4],
        help: rows[5],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_heights_grid_flexes() {
        let l = compute(Rect::new(0, 0, 80, 24));
        assert_eq!(l.header.height, 3);
        assert_eq!(l.selectors.height, 4);
        assert_eq!(l.buttons.height, 3);
        assert_eq!(l.status.height, 1);
        assert_eq!(l.grid.height, 24 - 3 - 4 - 3 - 1 - 1);
    }
    #[test]
    fn small_terminal_grid_min_one() {
        let l = compute(Rect::new(0, 0, 80, 12));
        assert!(l.grid.height >= 1);
    }
    #[test]
    fn help_bar_height_is_one() {
        let l = compute(Rect::new(0, 0, 80, 24));
        assert_eq!(l.help.height, 1);
    }
}
