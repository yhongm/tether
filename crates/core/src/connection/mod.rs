//! 连接管理：SSH 连接配置模型。

use crate::ssh::{AuthMethod, SshConfig};

/// 连接配置条目（持久化用）。
#[derive(Clone, Debug)]
pub struct ConnectionProfile {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: AuthMethod,
}

impl ConnectionProfile {
    pub fn to_ssh_config(&self) -> SshConfig {
        SshConfig {
            host: self.host.clone(),
            port: self.port,
            user: self.user.clone(),
            auth: self.auth.clone(),
        }
    }
}
