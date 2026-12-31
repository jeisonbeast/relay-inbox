use serde::Serialize;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Msg(String),
    #[error("Could not reach the mail server. For a Proton account, make sure Proton Mail Bridge is running and signed in.")]
    BridgeOffline,
    #[error("The server rejected the username or password. Proton: copy both again from Bridge > Mailbox details. Gmail, iCloud, Yahoo and Fastmail: use an app password, not your normal one.")]
    BadCredentials,
    #[error("Mail server error: {0}")]
    Imap(String),
    #[error("Could not send: {0}")]
    Smtp(String),
    #[error("Database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("File error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Keychain error: {0}")]
    Keyring(#[from] keyring::Error),
    #[error("Network error: {0}")]
    Http(#[from] reqwest::Error),
}

impl Error {
    pub fn msg(s: impl Into<String>) -> Self {
        Error::Msg(s.into())
    }
}

impl From<imap::Error> for Error {
    fn from(e: imap::Error) -> Self {
        match e {
            imap::Error::Io(_) | imap::Error::ConnectionLost => Error::BridgeOffline,
            imap::Error::No(ref m) if m.information.to_lowercase().contains("auth") || m.information.to_lowercase().contains("login") => {
                Error::BadCredentials
            }
            other => Error::Imap(other.to_string()),
        }
    }
}

// Commands hand errors to the UI as plain strings.
impl Serialize for Error {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
