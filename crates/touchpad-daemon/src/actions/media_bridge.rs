use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const MAX_FRAME_BYTES: usize = 64 * 1024;
const MAX_HANDSHAKE_BYTES: usize = 8192;

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (i, word) in w.iter_mut().take(16).enumerate() {
            let off = i * 4;
            *word = u32::from_be_bytes([chunk[off], chunk[off + 1], chunk[off + 2], chunk[off + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDCu32),
                _ => (b ^ c ^ d, 0xCA62_C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }

        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn compute_websocket_accept(client_key: &str) -> String {
    let mut buf = String::with_capacity(client_key.len() + WS_GUID.len());
    buf.push_str(client_key.trim());
    buf.push_str(WS_GUID);
    let digest = sha1(buf.as_bytes());
    base64_encode(&digest)
}

fn encode_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let len = payload.len();
    let mut frame = Vec::with_capacity(len + 10);
    frame.push(0x80 | (opcode & 0x0F));
    if len < 126 {
        frame.push(len as u8);
    } else if len <= u16::MAX as usize {
        frame.push(126);
        frame.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        frame.push(127);
        frame.extend_from_slice(&(len as u64).to_be_bytes());
    }
    frame.extend_from_slice(payload);
    frame
}

pub fn encode_text_frame(payload: &str) -> Vec<u8> {
    encode_frame(0x1, payload.as_bytes())
}

pub fn decode_client_frame(buf: &[u8]) -> Option<(u8, Vec<u8>, usize)> {
    if buf.len() < 2 {
        return None;
    }
    let opcode = buf[0] & 0x0F;
    let masked = (buf[1] & 0x80) != 0;
    let mut offset = 2usize;
    let payload_len = match buf[1] & 0x7F {
        126 => {
            if buf.len() < 4 {
                return None;
            }
            offset = 4;
            u16::from_be_bytes([buf[2], buf[3]]) as usize
        }
        127 => {
            if buf.len() < 10 {
                return None;
            }
            offset = 10;
            usize::try_from(u64::from_be_bytes([
                buf[2], buf[3], buf[4], buf[5], buf[6], buf[7], buf[8], buf[9],
            ]))
            .ok()?
        }
        n => n as usize,
    };

    if payload_len > MAX_FRAME_BYTES {
        return None;
    }

    let mask_key = if masked {
        if buf.len() < offset + 4 {
            return None;
        }
        let k = [buf[offset], buf[offset + 1], buf[offset + 2], buf[offset + 3]];
        offset += 4;
        Some(k)
    } else {
        None
    };

    if buf.len() < offset + payload_len {
        return None;
    }

    let mut payload = buf[offset..offset + payload_len].to_vec();
    if let Some(mask) = mask_key {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= mask[i % 4];
        }
    }

    Some((opcode, payload, offset + payload_len))
}

fn read_handshake_key(stream: &mut TcpStream) -> Option<String> {
    let mut buf = Vec::with_capacity(512);
    let mut chunk = [0u8; 512];
    loop {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let header = std::str::from_utf8(&buf[..end]).ok()?;
            for line in header.split("\r\n").skip(1) {
                if let Some((name, value)) = line.split_once(':') {
                    if name.trim().eq_ignore_ascii_case("sec-websocket-key") {
                        return Some(value.trim().to_string());
                    }
                }
            }
            return None;
        }
        if buf.len() > MAX_HANDSHAKE_BYTES {
            return None;
        }
    }
}

fn handle_client(
    mut stream: TcpStream,
    has_video: Arc<AtomicBool>,
    client_slot: Arc<Mutex<Option<(u64, TcpStream)>>>,
    generation: Arc<AtomicU64>,
) {
    let Some(key) = read_handshake_key(&mut stream) else {
        return;
    };
    let accept = compute_websocket_accept(&key);
    let response = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    if stream.write_all(response.as_bytes()).is_err() {
        return;
    }
    let _ = stream.flush();

    let Ok(writer) = stream.try_clone() else {
        return;
    };
    let conn_id = generation.fetch_add(1, Ordering::SeqCst) + 1;
    has_video.store(false, Ordering::Relaxed);
    if let Ok(mut guard) = client_slot.lock() {
        *guard = Some((conn_id, writer));
    }

    let mut accum = Vec::<u8>::new();
    let mut chunk = [0u8; 2048];
    loop {
        let Ok(n) = stream.read(&mut chunk) else {
            break;
        };
        if n == 0 {
            break;
        }
        accum.extend_from_slice(&chunk[..n]);
        if accum.len() > MAX_FRAME_BYTES * 2 {
            break;
        }
        while let Some((opcode, payload, consumed)) = decode_client_frame(&accum) {
            accum.drain(..consumed);
            match opcode {
                0x1 => {
                    if let Ok(text) = std::str::from_utf8(&payload) {
                        if let Ok(val) = serde_json::from_str::<serde_json::Value>(text) {
                            if val.get("type").and_then(|v| v.as_str()) == Some("state") {
                                if let Some(hv) = val.get("hasVideo").and_then(|v| v.as_bool()) {
                                    if generation.load(Ordering::Relaxed) == conn_id {
                                        has_video.store(hv, Ordering::Relaxed);
                                    }
                                }
                            }
                        }
                    }
                }
                0x8 => {
                    if let Ok(mut guard) = client_slot.lock() {
                        if guard.as_ref().map(|(id, _)| *id) == Some(conn_id) {
                            *guard = None;
                            has_video.store(false, Ordering::Relaxed);
                        }
                    }
                    return;
                }
                0x9 => {
                    let pong = encode_frame(0xA, &payload);
                    if let Ok(mut guard) = client_slot.lock() {
                        if let Some((id, ref mut s)) = *guard {
                            if id == conn_id && s.write_all(&pong).is_ok() {
                                let _ = s.flush();
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    if let Ok(mut guard) = client_slot.lock() {
        if guard.as_ref().map(|(id, _)| *id) == Some(conn_id) {
            *guard = None;
            has_video.store(false, Ordering::Relaxed);
        }
    }
}

pub struct MediaBridgeServer {
    has_video: Arc<AtomicBool>,
    client: Arc<Mutex<Option<(u64, TcpStream)>>>,
}

impl MediaBridgeServer {
    #[cfg(test)]
    pub fn new_disconnected() -> Self {
        Self {
            has_video: Arc::new(AtomicBool::new(false)),
            client: Arc::new(Mutex::new(None)),
        }
    }

    pub fn start(port: u16) -> Option<Self> {
        let listener = TcpListener::bind(("127.0.0.1", port)).ok()?;
        let has_video = Arc::new(AtomicBool::new(false));
        let client = Arc::new(Mutex::new(None));
        let generation = Arc::new(AtomicU64::new(0));

        let hv = Arc::clone(&has_video);
        let cl = Arc::clone(&client);
        let gen = Arc::clone(&generation);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ = stream.set_nodelay(true);
                let hv_c = Arc::clone(&hv);
                let cl_c = Arc::clone(&cl);
                let gen_c = Arc::clone(&gen);
                thread::spawn(move || handle_client(stream, hv_c, cl_c, gen_c));
            }
        });

        Some(Self { has_video, client })
    }

    pub fn try_send_seek(&self, delta_seconds: f32) -> bool {
        if !self.has_video.load(Ordering::Relaxed) {
            return false;
        }
        let payload = serde_json::json!({
            "type": "seek",
            "deltaSeconds": delta_seconds,
        })
        .to_string();
        let frame = encode_text_frame(&payload);
        let Ok(mut guard) = self.client.lock() else {
            return false;
        };
        let Some((_, ref mut stream)) = *guard else {
            return false;
        };
        if stream.write_all(&frame).is_ok() && stream.flush().is_ok() {
            true
        } else {
            *guard = None;
            self.has_video.store(false, Ordering::Relaxed);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_websocket_accept_key_matches_rfc6455_vector() {
        assert_eq!(
            compute_websocket_accept("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn test_websocket_text_frame_roundtrip() {
        let payload = r#"{"type":"seek","deltaSeconds":0.5}"#;
        let server_frame = encode_text_frame(payload);
        assert!(server_frame.len() >= 2 + payload.len());
        assert_eq!(server_frame[0], 0x81);
        assert_eq!(server_frame[1], payload.len() as u8);
        assert_eq!(&server_frame[2..], payload.as_bytes());

        // Construct a masked client text frame and decode it
        let mask = [0x37u8, 0xfa, 0x21, 0x3d];
        let mut client_frame = vec![0x81, 0x80 | payload.len() as u8];
        client_frame.extend_from_slice(&mask);
        for (i, &b) in payload.as_bytes().iter().enumerate() {
            client_frame.push(b ^ mask[i % 4]);
        }
        let (opcode, decoded, consumed) =
            decode_client_frame(&client_frame).expect("masked client frame should decode");
        assert_eq!(opcode, 0x1);
        assert_eq!(String::from_utf8(decoded).unwrap(), payload);
        assert_eq!(consumed, client_frame.len());
    }

    #[test]
    fn test_try_send_seek_returns_false_when_no_client_connected() {
        let bridge = MediaBridgeServer::new_disconnected();
        assert!(!bridge.try_send_seek(0.5));
    }
}
