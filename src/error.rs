use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("database error: {0}")]
    Db(#[from] DbError),
    #[error("config error: {0}")]
    Config(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Error)]
pub enum DbError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("table {0:?} not found")]
    NoSuchTable(String),
    #[error("column {0:?} not found in table {1:?}")]
    NoSuchColumn(String, String),
    #[error("query interrupted")]
    Interrupted,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn db_from_rusqlite() {
        let e: DbError = rusqlite::Error::QueryReturnedNoRows.into();
        assert!(matches!(e, DbError::Sqlite(_)));
    }
    #[test]
    fn display_works() {
        let e = AppError::Db(DbError::NoSuchTable("users".into()));
        assert_eq!(e.to_string(), "database error: table \"users\" not found");
    }
}
