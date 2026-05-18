mod db;
mod error;

use clap::Parser;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "sqlite-update", version)]
pub struct Cli { pub db_path: PathBuf }

fn main() -> std::process::ExitCode {
    let cli = Cli::parse();
    if !cli.db_path.exists() {
        eprintln!("error: database file not found: {}", cli.db_path.display());
        return std::process::ExitCode::from(1);
    }
    eprintln!("opened: {}", cli.db_path.display());
    std::process::ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;
    #[test] fn cli_requires_db_path() { assert!(Cli::try_parse_from(["sqlite-update"]).is_err()); }
    #[test] fn cli_accepts_db_path() {
        let cli = Cli::try_parse_from(["sqlite-update", "/tmp/foo.db"]).unwrap();
        assert_eq!(cli.db_path, PathBuf::from("/tmp/foo.db"));
    }
    #[test] fn cli_command_is_valid() { Cli::command().debug_assert(); }
}
