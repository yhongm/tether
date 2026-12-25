//! SFCP 帧编解码层。
//!
//! ## 帧格式（16 字节定长头 + 变长 payload）
//!
//! ```text
//! +--------+--------+--------+--------+
//! | magic (4 BE) = "SFCP"          |
//! +--------+--------+--------+--------+
//! | ver(1) | type(1) | flags(1) | rsv(1) |
//! +--------+--------+--------+--------+
//! |          payload_len (4 BE)     |
//! +---------------------------------+
//! |          request_id  (4 BE)     |
//! +---------------------------------+
//! |       payload (payload_len)     |
//! +---------------------------------+
//! ```
//!
//! - `magic = b"SFCP"`（`0x53_46_43_50`）
//! - `version = 1`
//! - `type` 见 [`FrameType`]
//! - `flags`: 最低位表示 RESPONSE（请求 vs 响应）
//! - `payload_len` 网络字节序 u32 BE

use bytes::{Buf, BufMut, Bytes, BytesMut};
use std::io;
use tokio_util::codec::{Decoder, Encoder};

/// SFCP 协议的 4 字节 magic。
pub const MAGIC: [u8; 4] = *b"SFCP";

/// 协议版本（当前为 1）。
pub const VERSION: u8 = 1;

/// 帧头长度（固定 16 字节）。
pub const HEADER_LEN: usize = 16;

/// 帧 payload 最大长度（64 MiB）。上限保护对端发畸形大帧不至于耗尽内存。
pub const MAX_PAYLOAD: u32 = 64 * 1024 * 1024;

/// 帧类型枚举。
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FrameType {
    Hello = 0x01,
    List = 0x02,
    ListEntry = 0x03,
    ListDone = 0x04,
    Stat = 0x05,
    StatResp = 0x06,
    Read = 0x07,
    ReadData = 0x08,
    ReadDone = 0x09,
    WriteBegin = 0x0A,
    WriteData = 0x0B,
    WriteDone = 0x0C,
    WriteOk = 0x0D,
    Mkdir = 0x0E,
    Rmdir = 0x0F,
    Remove = 0x10,
    Rename = 0x11,
    Ok = 0x12,
    Error = 0xF0,
    Close = 0xFF,
}

impl FrameType {
    pub fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            0x01 => Self::Hello,
            0x02 => Self::List,
            0x03 => Self::ListEntry,
            0x04 => Self::ListDone,
            0x05 => Self::Stat,
            0x06 => Self::StatResp,
            0x07 => Self::Read,
            0x08 => Self::ReadData,
            0x09 => Self::ReadDone,
            0x0A => Self::WriteBegin,
            0x0B => Self::WriteData,
            0x0C => Self::WriteDone,
            0x0D => Self::WriteOk,
            0x0E => Self::Mkdir,
            0x0F => Self::Rmdir,
            0x10 => Self::Remove,
            0x11 => Self::Rename,
            0x12 => Self::Ok,
            0xF0 => Self::Error,
            0xFF => Self::Close,
            _ => return None,
        })
    }
}

/// 帧 flags 字段。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameFlags(pub u8);

impl FrameFlags {
    pub const NONE: Self = Self(0);
    pub const RESPONSE: Self = Self(0b0000_0001);

    pub fn is_response(self) -> bool {
        self.0 & Self::RESPONSE.0 != 0
    }
}

/// 一帧。
#[derive(Debug, Clone)]
pub struct Frame {
    pub frame_type: FrameType,
    pub flags: FrameFlags,
    pub request_id: u32,
    pub payload: Bytes,
}

impl Frame {
    pub fn new(frame_type: FrameType, request_id: u32, payload: impl Into<Bytes>) -> Self {
        Self {
            frame_type,
            flags: FrameFlags::NONE,
            request_id,
            payload: payload.into(),
        }
    }

    pub fn new_response(
        frame_type: FrameType,
        request_id: u32,
        payload: impl Into<Bytes>,
    ) -> Self {
        Self {
            frame_type,
            flags: FrameFlags::RESPONSE,
            request_id,
            payload: payload.into(),
        }
    }

    /// 构造一个 ERROR 响应帧。
    /// payload wire 格式：`code: u32 BE | msg_len: u32 BE | msg_utf8`。
    pub fn new_error(request_id: u32, code: u32, message: &str) -> Self {
        let mut payload = BytesMut::new();
        payload.put_u32(code);
        let bytes = message.as_bytes();
        payload.put_u32(bytes.len() as u32);
        payload.extend_from_slice(bytes);
        Self::new_response(FrameType::Error, request_id, payload.freeze())
    }
}

/// 把帧编码进 `dst`。
pub fn encode_frame(frame: &Frame, dst: &mut BytesMut) -> io::Result<()> {
    if frame.payload.len() > MAX_PAYLOAD as usize {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "sfcp payload too large: {} > {}",
                frame.payload.len(),
                MAX_PAYLOAD
            ),
        ));
    }
    dst.reserve(HEADER_LEN + frame.payload.len());
    dst.put_slice(&MAGIC);
    dst.put_u8(VERSION);
    dst.put_u8(frame.frame_type as u8);
    dst.put_u8(frame.flags.0);
    dst.put_u8(0); // reserved
    dst.put_u32(frame.payload.len() as u32);
    dst.put_u32(frame.request_id);
    dst.extend_from_slice(&frame.payload);
    Ok(())
}

/// 尝试从 `src` 解码一帧。`Ok(None)` 表示数据不完整（需要更多字节）。
pub fn decode_frame(src: &mut BytesMut) -> io::Result<Option<Frame>> {
    if src.len() < HEADER_LEN {
        return Ok(None);
    }
    if src[..4] != MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "sfcp bad magic: expected {:?}, got {:?}",
                MAGIC,
                &src[..4]
            ),
        ));
    }
    let version = src[4];
    if version != VERSION {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("sfcp unsupported version: {}", version),
        ));
    }
    let frame_type = FrameType::from_u8(src[5]).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("sfcp unknown frame type: 0x{:02x}", src[5]),
        )
    })?;
    let flags = FrameFlags(src[6]);
    let payload_len = u32::from_be_bytes([src[8], src[9], src[10], src[11]]);
    if payload_len > MAX_PAYLOAD {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("sfcp payload too large: {}", payload_len),
        ));
    }
    let request_id = u32::from_be_bytes([src[12], src[13], src[14], src[15]]);
    let total = HEADER_LEN + payload_len as usize;
    if src.len() < total {
        return Ok(None);
    }
    src.advance(HEADER_LEN);
    let payload = src.split_to(payload_len as usize).freeze();
    Ok(Some(Frame {
        frame_type,
        flags,
        request_id,
        payload,
    }))
}

/// tokio codec 适配器。
#[derive(Debug, Default)]
pub struct FrameCodec;

impl Decoder for FrameCodec {
    type Item = Frame;
    type Error = io::Error;

    fn decode(&mut self, src: &mut BytesMut) -> io::Result<Option<Frame>> {
        decode_frame(src)
    }
}

impl Encoder<Frame> for FrameCodec {
    type Error = io::Error;

    fn encode(&mut self, frame: Frame, dst: &mut BytesMut) -> io::Result<()> {
        encode_frame(&frame, dst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_empty_payload() {
        let f = Frame::new(FrameType::Hello, 42, Bytes::new());
        let mut buf = BytesMut::new();
        encode_frame(&f, &mut buf).unwrap();
        assert_eq!(buf.len(), HEADER_LEN);
        let back = decode_frame(&mut buf).unwrap().unwrap();
        assert_eq!(back.frame_type, FrameType::Hello);
        assert_eq!(back.request_id, 42);
        assert!(back.payload.is_empty());
        assert!(!back.flags.is_response());
        assert_eq!(buf.len(), 0);
    }

    #[test]
    fn round_trip_with_payload() {
        let payload = Bytes::from_static(b"hello world");
        let f = Frame::new(FrameType::List, 7, payload.clone());
        let mut buf = BytesMut::new();
        encode_frame(&f, &mut buf).unwrap();
        let back = decode_frame(&mut buf).unwrap().unwrap();
        assert_eq!(back.frame_type, FrameType::List);
        assert_eq!(back.request_id, 7);
        assert_eq!(back.payload, payload);
    }

    #[test]
    fn response_flag_round_trip() {
        let f = Frame::new_response(FrameType::ListDone, 99, Bytes::from_static(b"3"));
        let mut buf = BytesMut::new();
        encode_frame(&f, &mut buf).unwrap();
        let back = decode_frame(&mut buf).unwrap().unwrap();
        assert!(back.flags.is_response());
    }

    #[test]
    fn partial_header_returns_none() {
        let mut buf = BytesMut::from(&MAGIC[..]);
        assert!(decode_frame(&mut buf).unwrap().is_none());
    }

    #[test]
    fn partial_payload_returns_none() {
        // header says 100 bytes but only 5 present
        let mut buf = BytesMut::new();
        buf.put_slice(&MAGIC);
        buf.put_u8(VERSION);
        buf.put_u8(FrameType::WriteData as u8);
        buf.put_u8(0);
        buf.put_u8(0);
        buf.put_u32(100); // payload_len
        buf.put_u32(1); // request_id
        buf.extend_from_slice(&[0u8; 5]);
        assert!(decode_frame(&mut buf).unwrap().is_none());
        assert_eq!(buf.len(), HEADER_LEN + 5); // 数据保留没消耗
    }

    #[test]
    fn bad_magic_is_error() {
        let mut buf = BytesMut::from(&b"XXXX"[..]);
        buf.put_u8(VERSION);
        buf.put_u8(0);
        buf.put_u8(0);
        buf.put_u8(0);
        buf.put_u32(0);
        buf.put_u32(0);
        let err = decode_frame(&mut buf).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn payload_too_large_is_error() {
        let mut buf = BytesMut::new();
        buf.put_slice(&MAGIC);
        buf.put_u8(VERSION);
        buf.put_u8(FrameType::Hello as u8);
        buf.put_u8(0);
        buf.put_u8(0);
        buf.put_u32(MAX_PAYLOAD + 1);
        buf.put_u32(0);
        let err = decode_frame(&mut buf).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(err.to_string().contains("too large"));
    }

    #[test]
    fn encode_oversized_payload_is_error() {
        let huge = Bytes::from(vec![0u8; (MAX_PAYLOAD + 1) as usize]);
        let f = Frame::new(FrameType::WriteData, 1, huge);
        let mut buf = BytesMut::new();
        let err = encode_frame(&f, &mut buf).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn frame_type_known_values() {
        assert_eq!(FrameType::from_u8(0x01), Some(FrameType::Hello));
        assert_eq!(FrameType::from_u8(0x12), Some(FrameType::Ok));
        assert_eq!(FrameType::from_u8(0xF0), Some(FrameType::Error));
        assert_eq!(FrameType::from_u8(0xFF), Some(FrameType::Close));
        assert_eq!(FrameType::from_u8(0xAB), None);
    }

    #[test]
    fn error_frame_payload_format() {
        let f = Frame::new_error(7, 404, "not found");
        let mut buf = BytesMut::new();
        encode_frame(&f, &mut buf).unwrap();
        let back = decode_frame(&mut buf).unwrap().unwrap();
        assert_eq!(back.frame_type, FrameType::Error);
        assert!(back.flags.is_response());
        let mut p = back.payload;
        let code = p.get_u32();
        let len = p.get_u32() as usize;
        assert_eq!(code, 404);
        assert_eq!(len, 9);
        let msg = std::str::from_utf8(&p[..len]).unwrap();
        assert_eq!(msg, "not found");
    }

    #[test]
    fn codec_uses_v2_header_size() {
        // sanity: header = magic(4) + ver(1) + type(1) + flags(1) + rsv(1) + payload_len(4) + request_id(4)
        //       = 16 字节
        let mut buf = BytesMut::new();
        let f = Frame::new(FrameType::Rename, 3, Bytes::from_static(b"abc"));
        FrameCodec.encode(f, &mut buf).unwrap();
        assert_eq!(buf.len(), HEADER_LEN + 3);
    }
}