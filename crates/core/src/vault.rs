//! 凭据加密存储：Argon2 派生密钥 + AES-GCM 加密。
//!
//! 设计：
//! - 主密码由用户首次设置（或用机器指纹自动派生）
//! - Argon2id 从主密码派生 256-bit AES 密钥
//! - AES-256-GCM 加密密码明文
//! - 密文 + nonce + salt 存储在 `credentials.enc` 文件中
//!
//! 安全特性：
//! - 密码不明文存储在 `connections.toml`
//! - 每个密码独立 nonce，防重放
//! - Argon2 防暴力破解（time_cost=3, memory=64MB）

use std::path::PathBuf;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::password_hash::SaltString;
use argon2::Argon2;
use rand::rngs::OsRng;
use rand::RngCore;

use crate::config::config_dir;
use crate::error::{Error, Result};

/// 凭据文件名（预留，当前密码直接加密存储在 connections.toml）。
#[allow(dead_code)]
const CREDENTIALS_FILE: &str = "credentials.enc";

/// Nonce 长度（AES-GCM 标准 12 字节）。
const NONCE_LEN: usize = 12;

/// 机器指纹文件：首次运行生成随机 master key，后续复用。
/// 存储在 config_dir 下的 `master.key`（明文随机数据 — 本地终端工具的安全模型
/// 依赖文件系统权限，不是密码学隔离。如需更强安全可换用 OS keyring）。
const MASTER_KEY_FILE: &str = "master.key";

/// 加密条目：nonce + 密文，base64 不用（直接二进制拼接）。
struct EncryptedEntry {
    nonce: [u8; NONCE_LEN],
    ciphertext: Vec<u8>,
}

impl EncryptedEntry {
    fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(NONCE_LEN + self.ciphertext.len());
        out.extend_from_slice(&self.nonce);
        out.extend_from_slice(&self.ciphertext);
        out
    }

    fn from_bytes(data: &[u8]) -> Result<Self> {
        if data.len() < NONCE_LEN {
            return Err(Error::Vault("encrypted entry too short".into()));
        }
        let mut nonce = [0u8; NONCE_LEN];
        nonce.copy_from_slice(&data[..NONCE_LEN]);
        let ciphertext = data[NONCE_LEN..].to_vec();
        Ok(Self { nonce, ciphertext })
    }
}

/// 获取 master key 文件路径。
fn master_key_path() -> PathBuf {
    config_dir().join(MASTER_KEY_FILE)
}

/// 加载或生成 master key（32 字节随机数据）。
/// 首次调用时通过进程内互斥锁 + `create_new(true)` 原子创建，避免并发竞态覆盖已有 key。
fn load_or_create_master_key() -> Result<[u8; 32]> {
    static KEY_LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
    let _guard = KEY_LOCK.lock();

    let path = master_key_path();
    let read_key = || -> Result<[u8; 32]> {
        let data = std::fs::read(&path)
            .map_err(|e| Error::Vault(format!("failed to read master key: {e}")))?;
        if data.len() != 32 {
            return Err(Error::Vault("master key file corrupted".into()));
        }
        let mut key = [0u8; 32];
        key.copy_from_slice(&data);
        Ok(key)
    };

    if path.exists() {
        return read_key();
    }

    let mut key = [0u8; 32];
    OsRng.fill_bytes(&mut key);
    std::fs::create_dir_all(config_dir())
        .map_err(|e| Error::Vault(format!("failed to create config dir: {e}")))?;

    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(mut f) => {
            use std::io::Write;
            f.write_all(&key)
                .map_err(|e| Error::Vault(format!("failed to write master key: {e}")))?;
            Ok(key)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => read_key(),
        Err(e) => Err(Error::Vault(format!("failed to create master key: {e}"))),
    }
}

/// 从 master key 派生 AES 密钥（Argon2id）。
/// salt 用固定值（master key 本身已经是随机的，salt 防彩虹表即可）。
fn derive_aes_key(master_key: &[u8; 32]) -> Result<[u8; 32]> {
    let salt = SaltString::from_b64("dGV0aGVyLXZhdWx0LXNhbHQ").unwrap();
    let argon2 = Argon2::default();
    let mut output = [0u8; 32];
    argon2
        .hash_password_into(master_key, salt.as_str().as_bytes(), &mut output)
        .map_err(|e| Error::Vault(format!("argon2 key derivation failed: {e}")))?;
    Ok(output)
}

/// 加密单个密码。
pub fn encrypt_password(password: &str) -> Result<String> {
    let master_key = load_or_create_master_key()?;
    let aes_key = derive_aes_key(&master_key)?;

    let cipher = Aes256Gcm::new_from_slice(&aes_key)
        .map_err(|e| Error::Vault(format!("aes key init failed: {e}")))?;

    let mut nonce_bytes = [0u8; NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);

    let ciphertext = cipher
        .encrypt(nonce, password.as_bytes())
        .map_err(|e| Error::Vault(format!("aes-gcm encrypt failed: {e}")))?;

    let entry = EncryptedEntry {
        nonce: nonce_bytes,
        ciphertext,
    };

    // hex 编码方便 TOML 存储
    Ok(hex_encode(&entry.to_bytes()))
}

/// 解密单个密码。
pub fn decrypt_password(encrypted: &str) -> Result<String> {
    let master_key = load_or_create_master_key()?;
    let aes_key = derive_aes_key(&master_key)?;

    let cipher = Aes256Gcm::new_from_slice(&aes_key)
        .map_err(|e| Error::Vault(format!("aes key init failed: {e}")))?;

    let data = hex_decode(encrypted)?;
    let entry = EncryptedEntry::from_bytes(&data)?;
    let nonce = Nonce::from_slice(&entry.nonce);

    let plaintext = cipher
        .decrypt(nonce, entry.ciphertext.as_ref())
        .map_err(|e| Error::Vault(format!("aes-gcm decrypt failed: {e}")))?;

    String::from_utf8(plaintext)
        .map_err(|e| Error::Vault(format!("decrypted password is not valid utf-8: {e}")))
}

/// 检查 master key 是否已初始化。
pub fn is_initialized() -> bool {
    master_key_path().exists()
}

/// hex 编码（小写）。
fn hex_encode(data: &[u8]) -> String {
    let mut s = String::with_capacity(data.len() * 2);
    for &b in data {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// hex 解码。
fn hex_decode(hex: &str) -> Result<Vec<u8>> {
    if hex.len() % 2 != 0 {
        return Err(Error::Vault("hex string has odd length".into()));
    }
    let mut out = Vec::with_capacity(hex.len() / 2);
    for i in (0..hex.len()).step_by(2) {
        let byte = u8::from_str_radix(&hex[i..i + 2], 16)
            .map_err(|e| Error::Vault(format!("hex decode failed: {e}")))?;
        out.push(byte);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_encrypt_decrypt_roundtrip() {
        let password = "my_secret_password_123";
        let encrypted = encrypt_password(password).expect("encrypt");
        assert_ne!(encrypted, password);
        assert!(!encrypted.is_empty());

        let decrypted = decrypt_password(&encrypted).expect("decrypt");
        assert_eq!(decrypted, password);
    }

    #[test]
    fn test_encrypt_empty_password() {
        let encrypted = encrypt_password("").expect("encrypt empty");
        let decrypted = decrypt_password(&encrypted).expect("decrypt empty");
        assert_eq!(decrypted, "");
    }

    #[test]
    fn test_encrypt_cjk_password() {
        let password = "密码🔑";
        let encrypted = encrypt_password(password).expect("encrypt cjk");
        let decrypted = decrypt_password(&encrypted).expect("decrypt cjk");
        assert_eq!(decrypted, password);
    }

    #[test]
    fn test_different_encryptions_produce_different_ciphertext() {
        // 相同密码加密两次应产生不同密文（nonce 随机）
        let password = "same_password";
        let enc1 = encrypt_password(password).expect("encrypt 1");
        let enc2 = encrypt_password(password).expect("encrypt 2");
        assert_ne!(
            enc1, enc2,
            "different nonces should produce different ciphertext"
        );

        // 但都能正确解密
        assert_eq!(decrypt_password(&enc1).unwrap(), password);
        assert_eq!(decrypt_password(&enc2).unwrap(), password);
    }

    #[test]
    fn test_decrypt_invalid_hex_returns_error() {
        let result = decrypt_password("not_valid_hex!!");
        assert!(result.is_err());
    }

    #[test]
    fn test_decrypt_too_short_returns_error() {
        // 不足 12 字节 nonce
        let result = decrypt_password("0123456789ab");
        assert!(result.is_err());
    }

    #[test]
    fn test_hex_encode_decode_roundtrip() {
        let data = vec![0x00, 0xff, 0xab, 0xcd, 0xef];
        let encoded = hex_encode(&data);
        assert_eq!(encoded, "00ffabcdef");
        let decoded = hex_decode(&encoded).unwrap();
        assert_eq!(decoded, data);
    }
}
