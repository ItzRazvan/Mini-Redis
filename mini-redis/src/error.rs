use std::error::Error;
use std::fmt;
use std::io;
use std::num::ParseFloatError;

#[derive(Debug)]
pub enum DbError {
    WrongType,
    Missing,
    NegativeExpirationTime,
    UnknownCommand,
    WrongArity,
    InvalidFloat(ParseFloatError),
    ConnectionError(io::Error),
}

impl Error for DbError {}

impl From<io::Error> for DbError {
    fn from(err: io::Error) -> Self {
        DbError::ConnectionError(err)
    }
}
impl From<ParseFloatError> for DbError {
    fn from(err: ParseFloatError) -> Self {
        DbError::InvalidFloat(err)
    }
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DbError::Missing => write!(f, "ERR Entry does not exist"),
            DbError::WrongType => {
                write!(
                    f,
                    "ERR Operation against a key holding the wrong kind of value"
                )
            }
            DbError::NegativeExpirationTime => write!(
                f,
                "ERR Tried to set a negative expiration time for an entry"
            ),
            DbError::UnknownCommand => write!(f, "ERR Unknown command"),
            DbError::WrongArity => write!(f, "ERR Wrong number of arguments"),
            DbError::InvalidFloat(e) => write!(f, "ERR Invalid float: {e}"),
            DbError::ConnectionError(e) => write!(f, "ERR Connection error: {e}"),
        }
    }
}