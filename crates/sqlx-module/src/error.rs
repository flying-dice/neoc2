use std::{
    fmt::{self, Display, Formatter},
    io,
};

use neoc_module::ErrorCode;
use sqlx::{error::ErrorKind, postgres::PgMessageTooLarge};

pub enum Error {
    Sqlx(sqlx::Error),
    Parameters {
        expected: usize,
        given: usize,
    },
    /// The number counts from 1, as in SQL.
    Parameter {
        number: usize,
        problem: String,
    },
    Column {
        name: String,
        problem: String,
    },
    /// The rows of a query have more than this.
    TooManyBytes(usize),
    /// PostgreSQL sent a message of more than this. Its connection cannot be used again.
    MessageTooLarge(usize),
    /// Only a script that calls the native module itself can get this.
    NoPool,
    Runtime(&'static io::Error),
    /// The system has no random bytes for a key.
    Random(getrandom::Error),
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        if let sqlx::Error::Io(io) = &error
            && let Some(inner) = io.get_ref()
            && let Some(&PgMessageTooLarge(most)) = inner.downcast_ref()
        {
            return Self::MessageTooLarge(most);
        }
        Self::Sqlx(error)
    }
}

impl Display for Error {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlx(error) => error.fmt(formatter),
            Self::Parameters { expected, given } => write!(
                formatter,
                "the statement has {expected} parameters, and {given} were bound"
            ),
            Self::Parameter { number, problem } => {
                write!(formatter, "cannot bind parameter ${number}: {problem}")
            }
            Self::Column { name, problem } => {
                write!(formatter, "cannot read column \"{name}\": {problem}")
            }
            Self::TooManyBytes(most) => write!(
                formatter,
                "the rows of this query have more than {} MiB. Select fewer at a time, with `LIMIT`. What it has written stays",
                most >> 20
            ),
            Self::MessageTooLarge(most) => write!(
                formatter,
                "PostgreSQL sent a message of more than {} MiB, such as a row with a large value. Select less of it, for example with `substr`. \
                What the query has written may stay",
                most >> 20
            ),
            Self::NoPool => formatter.write_str("there is no such pool"),
            Self::Runtime(error) => write!(formatter, "cannot start threads: {error}"),
            Self::Random(error) => write!(formatter, "cannot make a key: {error}"),
        }
    }
}

/// The names of the variants of sqlx's errors, and for one of PostgreSQL that of its kind.
impl ErrorCode for Error {
    fn code(&self) -> &str {
        match self {
            Self::Sqlx(sqlx::Error::Database(error)) => match error.kind() {
                ErrorKind::UniqueViolation => "unique_violation",
                ErrorKind::ForeignKeyViolation => "foreign_key_violation",
                ErrorKind::NotNullViolation => "not_null_violation",
                ErrorKind::CheckViolation => "check_violation",
                ErrorKind::ExclusionViolation => "exclusion_violation",
                _ => "database",
            },
            Self::Sqlx(sqlx::Error::Configuration(_)) => "configuration",
            Self::Sqlx(sqlx::Error::Io(_)) => "io",
            Self::Sqlx(sqlx::Error::Tls(_)) => "tls",
            Self::Sqlx(sqlx::Error::PoolTimedOut) => "pool_timed_out",
            Self::Parameters { .. } | Self::Parameter { .. } => "encode",
            Self::Column { .. } => "column_decode",
            Self::Runtime(_) | Self::Random(_) => "io",
            Self::Sqlx(_) | Self::TooManyBytes(_) | Self::MessageTooLarge(_) | Self::NoPool => {
                "error"
            }
        }
    }
}
