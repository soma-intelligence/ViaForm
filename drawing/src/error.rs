//! Errors with a stable code: a failing command answers `{"error": message, "code": code}`.

use std::fmt;

/// A drawing error: a stable machine `code` and a message for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrawError {
    pub code: String,
    pub message: String,
}

pub type Result<T> = std::result::Result<T, DrawError>;

/// Stable error codes.
pub mod codes {
    pub const INVALID_PARAMS: &str = "invalid_params";
    pub const NOT_FOUND: &str = "not_found";
    pub const FORMAT: &str = "format";
    pub const GEOMETRY: &str = "geometry";
    pub const IO: &str = "io";
    pub const CANCELLED: &str = "cancelled";
}

impl DrawError {
    pub fn new(code: &str, message: impl Into<String>) -> DrawError {
        DrawError { code: code.to_string(), message: message.into() }
    }
    pub fn params(message: impl Into<String>) -> DrawError {
        DrawError::new(codes::INVALID_PARAMS, message)
    }
    pub fn not_found(message: impl Into<String>) -> DrawError {
        DrawError::new(codes::NOT_FOUND, message)
    }
    pub fn format(message: impl Into<String>) -> DrawError {
        DrawError::new(codes::FORMAT, message)
    }
    pub fn geometry(message: impl Into<String>) -> DrawError {
        DrawError::new(codes::GEOMETRY, message)
    }
    pub fn io(message: impl Into<String>) -> DrawError {
        DrawError::new(codes::IO, message)
    }
    pub fn cancelled() -> DrawError {
        DrawError::new(codes::CANCELLED, "cancelled")
    }
}

impl fmt::Display for DrawError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for DrawError {}
