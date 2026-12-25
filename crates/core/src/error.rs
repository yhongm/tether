//! 错误类型。

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),

    #[error("pty: {0}")]
    Pty(String),

    #[error("ssh: {0}")]
    Ssh(String),

    #[error("config: {0}")]
    Config(String),

    #[error("not implemented: {0}")]
    NotImplemented(&'static str),

    #[error("vault: {0}")]
    Vault(String),
}
