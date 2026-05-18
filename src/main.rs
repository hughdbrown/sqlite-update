use clap::Parser;
use crossterm::event::{self, Event};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use rusqlite::Connection;
use sqlite_update::model::app::App;
use sqlite_update::{
    app_loop, db,
    event::{debounce, keymap},
    persist, ui,
};
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Parser, Debug)]
#[command(name = "sqlite-update", version)]
pub struct Cli {
    pub db_path: PathBuf,
}

fn main() -> std::process::ExitCode {
    let cli = Cli::parse();
    if !cli.db_path.exists() {
        eprintln!("error: database file not found: {}", cli.db_path.display());
        return std::process::ExitCode::from(1);
    }
    if let Err(e) = run(cli.db_path) {
        eprintln!("error: {e}");
        return std::process::ExitCode::from(1);
    }
    std::process::ExitCode::SUCCESS
}

fn run(db_path: PathBuf) -> io::Result<()> {
    let conn = Connection::open(&db_path).map_err(|e| io::Error::other(e.to_string()))?;
    let canon_path = std::fs::canonicalize(&db_path).unwrap_or_else(|_| db_path.clone());
    let state_key = persist::state::canonicalize_path(&db_path);
    let state_path = persist::state::state_file_path();
    let mut state = state_path
        .as_deref()
        .map(persist::state::load)
        .transpose()?
        .unwrap_or_default();

    let handles = db::worker::spawn(conn);

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout))?;

    let mut app = App::new(canon_path);
    let gen = db::request::ReqIdGen::new();
    handles
        .tx_req
        .send(db::request::DbRequest::ListTables { req_id: gen.next() })
        .ok();

    let mut filter_debounce = debounce::Debouncer::new(debounce::FILTER_DEBOUNCE);
    let mut persist_debounce = debounce::Debouncer::new(debounce::PERSIST_DEBOUNCE);
    let mut quit = false;

    while !quit {
        // Update render_rows from current terminal size.
        if let Ok(size) = terminal.size() {
            let layout =
                ui::layout::compute(ratatui::layout::Rect::new(0, 0, size.width, size.height));
            app.render_rows = layout.grid.height.saturating_sub(2) as usize;
        }

        terminal.draw(|f| ui::render(f, &app))?;

        // Drain worker responses through the tested seam.
        while let Ok(resp) = handles.rx_resp.try_recv() {
            let fx =
                app_loop::response::apply_db_response(&mut app, &state, &state_key, resp, &gen);
            dispatch_fx(
                &handles,
                &mut filter_debounce,
                &mut persist_debounce,
                &mut quit,
                fx,
            );
        }

        let now = Instant::now();
        let timeout = filter_debounce
            .remaining(now)
            .into_iter()
            .chain(persist_debounce.remaining(now))
            .min()
            .unwrap_or(Duration::from_millis(16))
            .min(Duration::from_millis(16));

        if event::poll(timeout)? {
            if let Event::Key(k) = event::read()? {
                let action = keymap::translate(&app, k);
                let fx = app_loop::apply_action(&mut app, action, &gen);
                dispatch_fx(
                    &handles,
                    &mut filter_debounce,
                    &mut persist_debounce,
                    &mut quit,
                    fx,
                );
            }
        }

        if filter_debounce.take_if_due(Instant::now()) {
            if let Some(table) = app.current_table.clone() {
                let cols: Vec<String> = app.columns.iter().map(|c| c.name.clone()).collect();
                let req_id = gen.next();
                app.latest_filter_req = req_id;
                handles.worker.interrupt.interrupt();
                handles
                    .tx_req
                    .send(db::request::DbRequest::FilterQuery {
                        req_id,
                        epoch: app.epoch,
                        table,
                        columns: cols,
                        selectors: app.selectors.clone(),
                    })
                    .ok();
            }
        }
        if persist_debounce.take_if_due(Instant::now()) {
            if let (Some(path), Some(table)) = (state_path.as_ref(), app.current_table.as_ref()) {
                let names: Vec<String> = app
                    .order
                    .iter()
                    .map(|i| app.columns[*i].name.clone())
                    .collect();
                state.set_order(&state_key, table, names);
                let _ = persist::state::save(path, &state);
            }
        }
    }

    handles.tx_req.send(db::request::DbRequest::Shutdown).ok();
    let _ = handles.worker.handle.join();
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    Ok(())
}

fn dispatch_fx(
    handles: &db::worker::WorkerHandles,
    filter: &mut debounce::Debouncer,
    persist_d: &mut debounce::Debouncer,
    quit: &mut bool,
    fx: Vec<app_loop::SideEffect>,
) {
    for f in fx {
        match f {
            app_loop::SideEffect::DbRequest(r) => {
                if matches!(r, db::request::DbRequest::FilterQuery { .. }) {
                    handles.worker.interrupt.interrupt();
                }
                handles.tx_req.send(r).ok();
            }
            app_loop::SideEffect::ArmFilterDebounce => filter.arm(Instant::now()),
            app_loop::SideEffect::ArmPersistDebounce => persist_d.arm(Instant::now()),
            app_loop::SideEffect::Quit => *quit = true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;
    #[test]
    fn cli_requires_db_path() {
        assert!(Cli::try_parse_from(["sqlite-update"]).is_err());
    }
    #[test]
    fn cli_accepts_db_path() {
        let cli = Cli::try_parse_from(["sqlite-update", "/tmp/foo.db"]).unwrap();
        assert_eq!(cli.db_path, PathBuf::from("/tmp/foo.db"));
    }
    #[test]
    fn cli_command_is_valid() {
        Cli::command().debug_assert();
    }
}
