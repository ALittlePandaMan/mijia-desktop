mod assets;
pub mod extensions;
pub mod package;

pub use assets::MAX_IMAGE;

#[derive(Debug)]
pub struct Error {
    pub kind: &'static str,
    pub message: String,
}

impl Error {
    fn new(kind: &'static str, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

fn invalid(message: &str) -> Error {
    Error::new("invalidInput", message)
}
