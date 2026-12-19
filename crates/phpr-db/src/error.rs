//! The errors of database access.

/// Why a database operation failed. The messages never contain passwords.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum DbError {
    /// The settings of the data source are incomplete or wrong.
    #[error("{message}")]
    Invalid {
        /// What is missing.
        message: String,
    },
    /// The server cannot be reached or refuses the login.
    #[error("{message}")]
    Connect {
        /// What the driver said.
        message: String,
    },
    /// The keychain cannot be used.
    #[error("The keychain cannot be used: {message}")]
    Keychain {
        /// What the keychain said.
        message: String,
    },
    /// A statement failed.
    #[error("{message}")]
    Query {
        /// What the driver said.
        message: String,
    },
}
