//! SFCP 各命令 payload 编解码原语。
//!
//! 所有整数都是网络字节序（big-endian）。
//! 字符串格式：`u32 BE 长度` + UTF-8 字节。

use bytes::{Buf, BufMut, Bytes, BytesMut};
use std::io;

use crate::sfcp::frame::FrameType;

/// 字符串最大长度（4 MiB）。保护对端发畸形超长串耗内存。
pub const MAX_STRING_LEN: u32 = 4 * 1024 * 1024;

/// 单次 READ/WRITE chunk 的默认大小（32 KiB）。
pub const DEFAULT_CHUNK: u32 = 32 * 1024;

/// 写一个字符串（u32 BE 长度 + UTF-8 字节）到 `dst`。
pub fn write_string(dst: &mut BytesMut, s: &str) -> io::Result<()> {
    let bytes = s.as_bytes();
    if bytes.len() > MAX_STRING_LEN as usize {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("sfcp string too long: {} > {}", bytes.len(), MAX_STRING_LEN),
        ));
    }
    dst.put_u32(bytes.len() as u32);
    dst.extend_from_slice(bytes);
    Ok(())
}

/// 从 `src` 读一个字符串。
pub fn read_string(src: &mut Bytes) -> io::Result<String> {
    if src.len() < 4 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "sfcp read_string: missing length",
        ));
    }
    let len = src.get_u32();
    if len > MAX_STRING_LEN {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("sfcp string too long: {}", len),
        ));
    }
    if src.len() < len as usize {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "sfcp read_string: missing bytes",
        ));
    }
    let bytes = src.split_to(len as usize);
    String::from_utf8(bytes.to_vec()).map_err(|e| {
        io::Error::new(io::ErrorKind::InvalidData, format!("sfcp invalid utf8: {}", e))
    })
}

/// 读一个可选的字符串（首字节 0 = None，1 = Some + 长度 + 内容）。
pub fn read_opt_string(src: &mut Bytes) -> io::Result<Option<String>> {
    if src.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "sfcp read_opt_string: missing tag",
        ));
    }
    let tag = src.get_u8();
    match tag {
        0 => Ok(None),
        1 => Ok(Some(read_string(src)?)),
        other => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("sfcp read_opt_string: bad tag {}", other),
        )),
    }
}

/// 写一个可选字符串。
pub fn write_opt_string(dst: &mut BytesMut, s: Option<&str>) -> io::Result<()> {
    match s {
        None => dst.put_u8(0),
        Some(v) => {
            dst.put_u8(1);
            write_string(dst, v)?;
        }
    }
    Ok(())
}

/// 读定长子串（不消耗长度前缀）。
/// 用于 `Frame::new_error` 的 payload 解码：`code(u32) + len(u32) + utf8`。
pub fn read_string_after_u32_len(src: &mut Bytes) -> io::Result<String> {
    read_string(src)
}

// ─── HELLO payload ──────────────────────────────────────────────
//
// wire: `version(u8) | capabilities(u32 BE)`
//
// HELLO 由 client 发给 server，server 用 OK + capabilities 响应。
// 当前 v1 capabilities 保留，client 可填 0。

pub fn encode_hello(capabilities: u32) -> Bytes {
    let mut buf = BytesMut::new();
    buf.put_u8(crate::sfcp::frame::VERSION);
    buf.put_u32(capabilities);
    buf.freeze()
}

pub fn decode_hello(payload: &[u8]) -> io::Result<(u8, u32)> {
    if payload.len() < 5 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "sfcp hello: too short",
        ));
    }
    let v = payload[0];
    let cap = u32::from_be_bytes([payload[1], payload[2], payload[3], payload[4]]);
    Ok((v, cap))
}

// ─── LIST payload ──────────────────────────────────────────────
//
// wire: `path: string`

pub fn encode_list(path: &str) -> Bytes {
    let mut buf = BytesMut::new();
    write_string(&mut buf, path).expect("string length sanity");
    buf.freeze()
}

// LIST_ENTRY payload (server -> client, 单条):
// wire: `name: string | is_dir: u8 | size: u64 BE | mtime: i64 BE`
pub fn encode_list_entry(name: &str, is_dir: bool, size: u64, mtime: i64) -> Bytes {
    let mut buf = BytesMut::new();
    write_string(&mut buf, name).expect("string length sanity");
    buf.put_u8(if is_dir { 1 } else { 0 });
    buf.put_u64(size);
    buf.put_i64(mtime);
    buf.freeze()
}

#[derive(Debug, Clone)]
pub struct ListEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub mtime: i64,
}

pub fn decode_list_entry(mut payload: Bytes) -> io::Result<ListEntry> {
    let name = read_string(&mut payload)?;
    if payload.len() < 1 + 8 + 8 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "sfcp list_entry: too short",
        ));
    }
    let is_dir = payload.get_u8() != 0;
    let size = payload.get_u64();
    let mtime = payload.get_i64();
    Ok(ListEntry {
        name,
        is_dir,
        size,
        mtime,
    })
}

// LIST_DONE payload (server -> client):
// wire: `total: u32 BE`
pub fn encode_list_done(total: u32) -> Bytes {
    let mut buf = BytesMut::new();
    buf.put_u32(total);
    buf.freeze()
}

pub fn decode_list_done(payload: &[u8]) -> io::Result<u32> {
    if payload.len() < 4 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "sfcp list_done: too short",
        ));
    }
    Ok(u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]))
}

// ─── STAT payload ──────────────────────────────────────────────
//
// STAT request: `path: string`
// STAT_RESP:    `is_dir(u8) | size(u64 BE) | mtime(i64 BE) | mode(u32 BE)`

#[derive(Debug, Clone)]
pub struct StatInfo {
    pub is_dir: bool,
    pub size: u64,
    pub mtime: i64,
    pub mode: u32,
}

pub fn encode_stat(path: &str) -> Bytes {
    encode_list(path) // 同 LIST 的格式
}

pub fn encode_stat_resp(info: &StatInfo) -> Bytes {
    let mut buf = BytesMut::new();
    buf.put_u8(if info.is_dir { 1 } else { 0 });
    buf.put_u64(info.size);
    buf.put_i64(info.mtime);
    buf.put_u32(info.mode);
    buf.freeze()
}

pub fn decode_stat_resp(mut payload: Bytes) -> io::Result<StatInfo> {
    if payload.len() < 1 + 8 + 8 + 4 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "sfcp stat_resp: too short",
        ));
    }
    let is_dir = payload.get_u8() != 0;
    let size = payload.get_u64();
    let mtime = payload.get_i64();
    let mode = payload.get_u32();
    Ok(StatInfo {
        is_dir,
        size,
        mtime,
        mode,
    })
}

// ─── READ payload ──────────────────────────────────────────────
//
// READ request:    `path: string | offset: u64 BE | len: u32 BE`
// READ_DATA:       `offset: u64 BE | data: bytes (rest)`
//   - data 长度由 frame.payload_len - 8 推出
// READ_DONE:       `total_bytes: u64 BE`

pub fn encode_read_request(path: &str, offset: u64, len: u32) -> Bytes {
    let mut buf = BytesMut::new();
    write_string(&mut buf, path).expect("string length sanity");
    buf.put_u64(offset);
    buf.put_u32(len);
    buf.freeze()
}

pub fn decode_read_request(mut payload: Bytes) -> io::Result<(String, u64, u32)> {
    let path = read_string(&mut payload)?;
    if payload.len() < 8 + 4 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "sfcp read_request: too short",
        ));
    }
    let offset = payload.get_u64();
    let len = payload.get_u32();
    Ok((path, offset, len))
}

pub fn encode_read_data(offset: u64, data: &[u8]) -> Bytes {
    let mut buf = BytesMut::new();
    buf.put_u64(offset);
    buf.extend_from_slice(data);
    buf.freeze()
}

pub fn decode_read_data(mut payload: Bytes) -> io::Result<(u64, Bytes)> {
    if payload.len() < 8 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "sfcp read_data: too short",
        ));
    }
    let offset = payload.get_u64();
    let data = payload.split_to(payload.len());
    Ok((offset, data))
}

pub fn encode_read_done(total: u64) -> Bytes {
    let mut buf = BytesMut::new();
    buf.put_u64(total);
    buf.freeze()
}

pub fn decode_read_done(mut payload: Bytes) -> io::Result<u64> {
    if payload.len() < 8 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "sfcp read_done: too short",
        ));
    }
    Ok(payload.get_u64())
}

// ─── WRITE payload ─────────────────────────────────────────────
//
// WRITE_BEGIN:  `path: string | total_size: u64 BE | has_hash(u8) | sha256(32 if has_hash=1)`
// WRITE_DATA:   `offset: u64 BE | data: bytes (rest)`
// WRITE_DONE:   `final_sha256: 32 bytes`
// WRITE_OK:     `bytes_written: u64 BE`

pub fn encode_write_begin(path: &str, total_size: u64, expected_sha256: Option<&[u8; 32]>) -> Bytes {
    let mut buf = BytesMut::new();
    write_string(&mut buf, path).expect("string length sanity");
    buf.put_u64(total_size);
    match expected_sha256 {
        Some(h) => {
            buf.put_u8(1);
            buf.extend_from_slice(h);
        }
        None => buf.put_u8(0),
    }
    buf.freeze()
}

#[derive(Debug)]
pub struct WriteBegin {
    pub path: String,
    pub total_size: u64,
    pub expected_sha256: Option<[u8; 32]>,
}

pub fn decode_write_begin(mut payload: Bytes) -> io::Result<WriteBegin> {
    let path = read_string(&mut payload)?;
    if payload.len() < 8 + 1 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "sfcp write_begin: too short",
        ));
    }
    let total_size = payload.get_u64();
    let has = payload.get_u8();
    let expected_sha256 = if has == 1 {
        if payload.len() < 32 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "sfcp write_begin: missing sha256",
            ));
        }
        let mut h = [0u8; 32];
        payload.copy_to_slice(&mut h);
        Some(h)
    } else {
        None
    };
    Ok(WriteBegin {
        path,
        total_size,
        expected_sha256,
    })
}

pub fn encode_write_data(offset: u64, data: &[u8]) -> Bytes {
    encode_read_data(offset, data) // 同 READ_DATA 格式
}

pub fn decode_write_data(payload: Bytes) -> io::Result<(u64, Bytes)> {
    decode_read_data(payload)
}

pub fn encode_write_done(sha256: &[u8; 32]) -> Bytes {
    Bytes::copy_from_slice(sha256)
}

pub fn decode_write_done(payload: &[u8]) -> io::Result<[u8; 32]> {
    if payload.len() < 32 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "sfcp write_done: too short",
        ));
    }
    let mut h = [0u8; 32];
    h.copy_from_slice(&payload[..32]);
    Ok(h)
}

pub fn encode_write_ok(bytes_written: u64) -> Bytes {
    let mut buf = BytesMut::new();
    buf.put_u64(bytes_written);
    buf.freeze()
}

pub fn decode_write_ok(mut payload: Bytes) -> io::Result<u64> {
    if payload.len() < 8 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "sfcp write_ok: too short",
        ));
    }
    Ok(payload.get_u64())
}

// ─── 简单请求 payload：MKDIR / RMDIR / REMOVE ──────────────────
//
// 都是单一 path 字符串。
pub fn encode_simple_path(path: &str) -> Bytes {
    encode_list(path) // 同 LIST path 格式
}

pub fn decode_simple_path(mut payload: Bytes) -> io::Result<String> {
    read_string(&mut payload)
}

// ─── RENAME payload ─────────────────────────────────────────────
//
// wire: `from: string | to: string`

#[derive(Debug)]
pub struct RenamePaths {
    pub from: String,
    pub to: String,
}

pub fn encode_rename(from: &str, to: &str) -> Bytes {
    let mut buf = BytesMut::new();
    write_string(&mut buf, from).expect("string length sanity");
    write_string(&mut buf, to).expect("string length sanity");
    buf.freeze()
}

pub fn decode_rename(mut payload: Bytes) -> io::Result<RenamePaths> {
    let from = read_string(&mut payload)?;
    let to = read_string(&mut payload)?;
    Ok(RenamePaths { from, to })
}

// ─── ERROR payload 解码 ────────────────────────────────────────
//
// wire: `code(u32 BE) | msg_len(u32 BE) | utf8`

#[derive(Debug, Clone)]
pub struct ErrorPayload {
    pub code: u32,
    pub message: String,
}

pub fn decode_error(mut payload: Bytes) -> io::Result<ErrorPayload> {
    if payload.len() < 4 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "sfcp error: missing code",
        ));
    }
    let code = payload.get_u32();
    let message = read_string(&mut payload)?;
    Ok(ErrorPayload { code, message })
}

/// 标准错误码。
pub mod err {
    pub const NOT_FOUND: u32 = 1;
    pub const PERMISSION_DENIED: u32 = 2;
    pub const IS_A_DIRECTORY: u32 = 3;
    pub const NOT_A_DIRECTORY: u32 = 4;
    pub const ALREADY_EXISTS: u32 = 5;
    pub const INVALID_ARGUMENT: u32 = 6;
    pub const IO_ERROR: u32 = 7;
    pub const PROTOCOL: u32 = 8;
    pub const CHECKSUM_MISMATCH: u32 = 9;
    pub const UNSUPPORTED: u32 = 10;
}

/// `FrameType` 的人类可读名称（用于日志/错误）。
pub fn frame_type_name(t: FrameType) -> &'static str {
    match t {
        FrameType::Hello => "HELLO",
        FrameType::List => "LIST",
        FrameType::ListEntry => "LIST_ENTRY",
        FrameType::ListDone => "LIST_DONE",
        FrameType::Stat => "STAT",
        FrameType::StatResp => "STAT_RESP",
        FrameType::Read => "READ",
        FrameType::ReadData => "READ_DATA",
        FrameType::ReadDone => "READ_DONE",
        FrameType::WriteBegin => "WRITE_BEGIN",
        FrameType::WriteData => "WRITE_DATA",
        FrameType::WriteDone => "WRITE_DONE",
        FrameType::WriteOk => "WRITE_OK",
        FrameType::Mkdir => "MKDIR",
        FrameType::Rmdir => "RMDIR",
        FrameType::Remove => "REMOVE",
        FrameType::Rename => "RENAME",
        FrameType::Ok => "OK",
        FrameType::Error => "ERROR",
        FrameType::Close => "CLOSE",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_round_trip() {
        let mut buf = BytesMut::new();
        write_string(&mut buf, "/home/user").unwrap();
        let mut bytes = buf.freeze();
        let s = read_string(&mut bytes).unwrap();
        assert_eq!(s, "/home/user");
        assert!(bytes.is_empty());
    }

    #[test]
    fn string_empty() {
        let mut buf = BytesMut::new();
        write_string(&mut buf, "").unwrap();
        let mut bytes = buf.freeze();
        let s = read_string(&mut bytes).unwrap();
        assert_eq!(s, "");
    }

    #[test]
    fn string_unicode() {
        let mut buf = BytesMut::new();
        write_string(&mut buf, "/中文/🎉").unwrap();
        let mut bytes = buf.freeze();
        let s = read_string(&mut bytes).unwrap();
        assert_eq!(s, "/中文/🎉");
    }

    #[test]
    fn string_too_long() {
        let huge = "x".repeat((MAX_STRING_LEN + 1) as usize);
        let mut buf = BytesMut::new();
        let err = write_string(&mut buf, &huge).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn opt_string_some_none() {
        let mut buf = BytesMut::new();
        write_opt_string(&mut buf, None).unwrap();
        let mut b = buf.freeze();
        assert!(read_opt_string(&mut b).unwrap().is_none());

        let mut buf = BytesMut::new();
        write_opt_string(&mut buf, Some("hi")).unwrap();
        let mut b = buf.freeze();
        assert_eq!(read_opt_string(&mut b).unwrap().as_deref(), Some("hi"));
    }

    #[test]
    fn hello_round_trip() {
        let bytes = encode_hello(0);
        let (v, cap) = decode_hello(&bytes).unwrap();
        assert_eq!(v, crate::sfcp::frame::VERSION);
        assert_eq!(cap, 0);
    }

    #[test]
    fn list_entry_round_trip() {
        let bytes = encode_list_entry("foo.txt", false, 1234, 1700000000);
        let entry = decode_list_entry(bytes).unwrap();
        assert_eq!(entry.name, "foo.txt");
        assert!(!entry.is_dir);
        assert_eq!(entry.size, 1234);
        assert_eq!(entry.mtime, 1700000000);
    }

    #[test]
    fn list_done_round_trip() {
        let bytes = encode_list_done(7);
        assert_eq!(decode_list_done(&bytes).unwrap(), 7);
    }

    #[test]
    fn stat_resp_round_trip() {
        let info = StatInfo {
            is_dir: true,
            size: 4096,
            mtime: 1700000000,
            mode: 0o755,
        };
        let bytes = encode_stat_resp(&info);
        let back = decode_stat_resp(bytes).unwrap();
        assert!(back.is_dir);
        assert_eq!(back.size, 4096);
        assert_eq!(back.mtime, 1700000000);
        assert_eq!(back.mode, 0o755);
    }

    #[test]
    fn read_request_round_trip() {
        let bytes = encode_read_request("/etc/hosts", 1024, 256);
        let (p, o, l) = decode_read_request(bytes).unwrap();
        assert_eq!(p, "/etc/hosts");
        assert_eq!(o, 1024);
        assert_eq!(l, 256);
    }

    #[test]
    fn read_data_round_trip() {
        let bytes = encode_read_data(99, b"abc");
        let (o, d) = decode_read_data(bytes).unwrap();
        assert_eq!(o, 99);
        assert_eq!(&d[..], b"abc");
    }

    #[test]
    fn write_begin_no_hash() {
        let bytes = encode_write_begin("/tmp/x", 100, None);
        let parsed = decode_write_begin(bytes).unwrap();
        assert_eq!(parsed.path, "/tmp/x");
        assert_eq!(parsed.total_size, 100);
        assert!(parsed.expected_sha256.is_none());
    }

    #[test]
    fn write_begin_with_hash() {
        let mut h = [0u8; 32];
        for (i, b) in h.iter_mut().enumerate() {
            *b = i as u8;
        }
        let bytes = encode_write_begin("/tmp/x", 100, Some(&h));
        let parsed = decode_write_begin(bytes).unwrap();
        assert_eq!(parsed.expected_sha256, Some(h));
    }

    #[test]
    fn rename_round_trip() {
        let bytes = encode_rename("/a", "/b");
        let p = decode_rename(bytes).unwrap();
        assert_eq!(p.from, "/a");
        assert_eq!(p.to, "/b");
    }

    #[test]
    fn write_done_round_trip() {
        let h = [42u8; 32];
        let bytes = encode_write_done(&h);
        let back = decode_write_done(&bytes).unwrap();
        assert_eq!(back, h);
    }

    #[test]
    fn error_decode() {
        let mut buf = BytesMut::new();
        buf.put_u32(404);
        buf.put_u32(9);
        buf.extend_from_slice(b"not found");
        let parsed = decode_error(buf.freeze()).unwrap();
        assert_eq!(parsed.code, 404);
        assert_eq!(parsed.message, "not found");
    }

    #[test]
    fn frame_type_name_for_all() {
        // sanity: 所有 FrameType 都映射到非空字符串
        for v in 0u8..=255 {
            if let Some(t) = crate::sfcp::frame::FrameType::from_u8(v) {
                assert!(!frame_type_name(t).is_empty());
            }
        }
    }
}