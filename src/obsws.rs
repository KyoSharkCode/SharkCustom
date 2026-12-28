//! Talks to OBS through its WebSocket server (obs-websocket 5, included in OBS 28+)
//! to know when it starts and stops streaming. Plain std networking on localhost and a
//! minimal WebSocket client, so it builds and is tested on Linux too.
//!
//! Nothing is polled: once connected, OBS sends an event when the stream starts or
//! stops and the thread sleeps on the socket in between.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

/// Events of the "Outputs" category (StreamStateChanged).
const SUB_OUTPUTS: u32 = 1 << 6;

#[derive(Debug, PartialEq, Eq)]
pub enum End {
    /// OBS closed (or its server was turned off).
    Closed,
    /// No server on the port: the WebSocket server is off in OBS.
    NoServer,
    /// OBS asks for a password and none is saved.
    NeedPassword,
    /// The saved password was refused.
    BadPassword,
    /// The connection was stopped from our side.
    Stopped,
    Error(String),
}

/// Connects to OBS on `port` and calls `on_live` with the stream state: once on
/// connecting, then on every change. `on_socket` gets a handle that can be shut down
/// to end the connection from another thread. Returns when the connection ends.
pub fn run(
    port: u16,
    password: Option<&str>,
    on_socket: impl FnOnce(TcpStream),
    mut on_live: impl FnMut(bool),
    stopped: impl Fn() -> bool,
) -> End {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut s = match TcpStream::connect_timeout(&addr, Duration::from_secs(2)) {
        Ok(s) => s,
        Err(_) => return End::NoServer,
    };
    let _ = s.set_nodelay(true);
    if let Ok(c) = s.try_clone() {
        on_socket(c);
    }
    // The handshake must not hang forever; afterwards reads wait for OBS's events.
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    if let Err(e) = handshake(&mut s, port) {
        return End::Error(e);
    }
    let mut ws = Ws { s, buf: Vec::new() };
    let hello = match ws.read_text() {
        Ok(t) => t,
        Err(e) => return End::Error(e),
    };
    let hello: serde_json::Value = serde_json::from_str(&hello).unwrap_or_default();
    let mut identify = serde_json::json!({
        "op": 1,
        "d": { "rpcVersion": 1, "eventSubscriptions": SUB_OUTPUTS }
    });
    if let Some(a) = hello["d"]["authentication"].as_object() {
        let Some(pw) = password.filter(|p| !p.is_empty()) else {
            return End::NeedPassword;
        };
        let (salt, challenge) = (
            a.get("salt").and_then(|v| v.as_str()).unwrap_or(""),
            a.get("challenge").and_then(|v| v.as_str()).unwrap_or(""),
        );
        identify["d"]["authentication"] = auth(pw, salt, challenge).into();
    }
    if let Err(e) = ws.send_text(&identify.to_string()) {
        return End::Error(e);
    }
    match ws.read_text() {
        Ok(t) if op(&t) == Some(2) => {}
        Ok(_) => return End::Error("respuesta inesperada de OBS".into()),
        Err(e) if e.contains("4009") => return End::BadPassword,
        Err(e) => return End::Error(e),
    }
    let ask = r#"{"op":6,"d":{"requestType":"GetStreamStatus","requestId":"estado"}}"#;
    if let Err(e) = ws.send_text(ask) {
        return End::Error(e);
    }
    let _ = ws.s.set_read_timeout(None);
    loop {
        let text = match ws.read_text() {
            Ok(t) => t,
            Err(_) if stopped() => return End::Stopped,
            Err(_) => return End::Closed,
        };
        if let Some(live) = stream_state(&text) {
            on_live(live);
        }
    }
}

fn op(text: &str) -> Option<u64> {
    serde_json::from_str::<serde_json::Value>(text).ok()?["op"].as_u64()
}

/// The stream state in an OBS message: the answer to GetStreamStatus or a
/// StreamStateChanged event.
pub fn stream_state(text: &str) -> Option<bool> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let d = &v["d"];
    match v["op"].as_u64()? {
        5 if d["eventType"] == "StreamStateChanged" => d["eventData"]["outputActive"].as_bool(),
        7 if d["requestType"] == "GetStreamStatus" => d["responseData"]["outputActive"].as_bool(),
        _ => None,
    }
}

/// obs-websocket's authentication string.
pub fn auth(password: &str, salt: &str, challenge: &str) -> String {
    let secret = base64(&sha256(format!("{password}{salt}").as_bytes()));
    base64(&sha256(format!("{secret}{challenge}").as_bytes()))
}

fn handshake(s: &mut TcpStream, port: u16) -> Result<(), String> {
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(7);
    let key = base64(&sha256(&seed.to_le_bytes())[..16]);
    let req = format!(
        "GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\n\
         Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\
         Sec-WebSocket-Protocol: obswebsocket.json\r\n\r\n"
    );
    s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > 8192 || s.read(&mut b).map_err(|e| e.to_string())? == 0 {
            return Err("OBS cerró la conexión".into());
        }
        head.push(b[0]);
    }
    let first = String::from_utf8_lossy(&head);
    if first.split_whitespace().nth(1) == Some("101") {
        Ok(())
    } else {
        Err("OBS no aceptó la conexión".into())
    }
}

struct Ws {
    s: TcpStream,
    buf: Vec<u8>,
}

impl Ws {
    fn send_text(&mut self, text: &str) -> Result<(), String> {
        self.send(0x1, text.as_bytes())
    }

    fn send(&mut self, opcode: u8, data: &[u8]) -> Result<(), String> {
        let frame = encode_frame(opcode, data, mask_key());
        self.s.write_all(&frame).map_err(|e| e.to_string())
    }

    fn read_exact(&mut self, n: usize) -> Result<Vec<u8>, String> {
        let mut out = vec![0u8; n];
        self.s.read_exact(&mut out).map_err(|e| e.to_string())?;
        Ok(out)
    }

    /// The next whole text message (answering pings on the way).
    fn read_text(&mut self) -> Result<String, String> {
        loop {
            let h = self.read_exact(2)?;
            let (fin, opcode) = (h[0] & 0x80 != 0, h[0] & 0x0F);
            let masked = h[1] & 0x80 != 0;
            let len = match h[1] & 0x7F {
                126 => {
                    let b = self.read_exact(2)?;
                    u16::from_be_bytes([b[0], b[1]]) as usize
                }
                127 => {
                    let b = self.read_exact(8)?;
                    let mut a = [0u8; 8];
                    a.copy_from_slice(&b);
                    u64::from_be_bytes(a) as usize
                }
                n => n as usize,
            };
            if len > 16 << 20 {
                return Err("mensaje demasiado grande".into());
            }
            let key = if masked {
                self.read_exact(4)?
            } else {
                Vec::new()
            };
            let mut data = self.read_exact(len)?;
            if masked {
                for (i, b) in data.iter_mut().enumerate() {
                    *b ^= key[i % 4];
                }
            }
            match opcode {
                0x0 | 0x1 => {
                    self.buf.extend_from_slice(&data);
                    if fin {
                        let text = String::from_utf8_lossy(&self.buf).into_owned();
                        self.buf.clear();
                        return Ok(text);
                    }
                }
                0x8 => {
                    let code = if data.len() >= 2 {
                        u16::from_be_bytes([data[0], data[1]])
                    } else {
                        1000
                    };
                    return Err(format!("cerrado ({code})"));
                }
                0x9 => self.send(0xA, &data)?,
                _ => {}
            }
        }
    }
}

fn mask_key() -> [u8; 4] {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0x5A5A5A5A);
    n.to_le_bytes()
}

/// A client frame (always masked, as WebSocket requires).
pub fn encode_frame(opcode: u8, data: &[u8], key: [u8; 4]) -> Vec<u8> {
    let mut f = vec![0x80 | opcode];
    match data.len() {
        n if n < 126 => f.push(0x80 | n as u8),
        n if n <= 0xFFFF => {
            f.push(0x80 | 126);
            f.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            f.push(0x80 | 127);
            f.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    f.extend_from_slice(&key);
    f.extend(data.iter().enumerate().map(|(i, b)| b ^ key[i % 4]));
    f
}

pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[4 * i],
                block[4 * i + 1],
                block[4 * i + 2],
                block[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 32];
    for (i, v) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    #[test]
    fn sha256_vectors() {
        assert_eq!(
            hex(&sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let long = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        assert_eq!(
            hex(&sha256(long)),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn base64_padding() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn auth_is_two_rounds() {
        let secret = base64(&sha256(b"clavesalt"));
        let want = base64(&sha256(format!("{secret}reto").as_bytes()));
        assert_eq!(auth("clave", "salt", "reto"), want);
    }

    #[test]
    fn frames_are_masked() {
        let f = encode_frame(1, b"Hi", [1, 2, 3, 4]);
        assert_eq!(f, vec![0x81, 0x82, 1, 2, 3, 4, b'H' ^ 1, b'i' ^ 2]);
        let long = encode_frame(1, &[0u8; 300], [0; 4]);
        assert_eq!(&long[..4], &[0x81, 0x80 | 126, 1, 44]);
    }

    #[test]
    fn reads_the_stream_state() {
        let ev = r#"{"op":5,"d":{"eventType":"StreamStateChanged","eventData":{"outputActive":true,"outputState":"OBS_WEBSOCKET_OUTPUT_STARTED"}}}"#;
        assert_eq!(stream_state(ev), Some(true));
        let res = r#"{"op":7,"d":{"requestType":"GetStreamStatus","requestId":"estado","requestStatus":{"result":true,"code":100},"responseData":{"outputActive":false}}}"#;
        assert_eq!(stream_state(res), Some(false));
        let other =
            r#"{"op":5,"d":{"eventType":"RecordStateChanged","eventData":{"outputActive":true}}}"#;
        assert_eq!(stream_state(other), None);
        assert_eq!(stream_state("basura"), None);
    }

    #[test]
    fn no_server_is_reported() {
        // Port 9 (discard) is never an OBS server on a test machine.
        let end = run(9, None, |_| {}, |_| {}, || false);
        assert!(matches!(end, End::NoServer | End::Error(_)));
    }
}
