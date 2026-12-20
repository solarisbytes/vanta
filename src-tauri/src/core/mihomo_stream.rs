//! Forwards Mihomo's `/traffic` and `/memory` WebSocket streams to the webview
//! as Tauri events so the frontend never needs the controller secret.

use crate::core::manager::CoreManager;
use crate::core::models::{MihomoMemoryUsage, MihomoTrafficRate};
use crate::core::window_state::main_window_active;
use crate::t;
use base64::Engine;
use sha1::{Digest, Sha1};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::TcpStream;

const SESSION_POLL: Duration = Duration::from_millis(800);
const RECONNECT_DELAY: Duration = Duration::from_millis(500);
const MAX_RECONNECT_DELAY: Duration = Duration::from_secs(8);
const FRAME_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_FRAME_BYTES: usize = 1024 * 1024;
const MAX_HANDSHAKE_LINE_BYTES: usize = 4096;
const MAX_HANDSHAKE_TOTAL_BYTES: usize = 16 * 1024;
const WEBSOCKET_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

fn reconnect_delay(failures: u32) -> Duration {
    let exponent = failures.saturating_sub(1).min(4);
    RECONNECT_DELAY
        .saturating_mul(1u32 << exponent)
        .min(MAX_RECONNECT_DELAY)
}

pub fn spawn_stream_forwarder(app: AppHandle, core: Arc<CoreManager>) {
    tauri::async_runtime::spawn(async move {
        let mut failures: u32 = 0;
        let mut last_logged: Option<String> = None;
        loop {
            let Some((port, secret, started_at)) = core.traffic_session().await else {
                crate::core::tray::reset_tray_traffic(&app);
                failures = 0;
                last_logged = None;
                tokio::time::sleep(SESSION_POLL).await;
                continue;
            };
            let session_core = core.clone();
            let session_secret = secret.clone();
            let session_changed = async move {
                loop {
                    tokio::time::sleep(SESSION_POLL).await;
                    match session_core.traffic_session().await {
                        Some((polled_port, polled_secret, polled_started_at))
                            if polled_port == port
                                && polled_secret == session_secret
                                && polled_started_at == started_at => {}
                        _ => return,
                    }
                }
            };

            let result = tokio::select! {
                _ = session_changed => Ok(()),
                result = stream_both(app.clone(), port, secret) => result,
            };
            match result {
                Ok(()) => {
                    crate::core::tray::reset_tray_traffic(&app);
                    failures = 0;
                    last_logged = None;
                    tokio::time::sleep(RECONNECT_DELAY).await;
                }
                Err(err) => {
                    // Log each distinct failure once so a persistent failure does
                    // not flood stderr on every retry.
                    if last_logged.as_deref() != Some(err.as_str()) {
                        eprintln!("[vanta] Mihomo stream disconnected: {err}");
                        last_logged = Some(err);
                    }
                    failures = failures.saturating_add(1);
                    tokio::time::sleep(reconnect_delay(failures)).await;
                }
            }
        }
    });
}

async fn stream_both(app: AppHandle, port: u16, secret: String) -> Result<(), String> {
    let traffic = WsClient::connect(port, "/traffic", &secret).await?;
    let memory = WsClient::connect(port, "/memory", &secret).await?;
    // Each pump owns its reader exclusively. `try_join!` never cancels one pump
    // mid-frame while the other is making progress; both only stop together on
    // connection error, when the sockets are closed anyway.
    tokio::try_join!(pump_traffic(traffic, app.clone()), pump_memory(memory, app))?;
    Ok(())
}

async fn pump_traffic(mut client: WsClient, app: AppHandle) -> Result<(), String> {
    loop {
        let text = client.next_text().await?;
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
            let rate = MihomoTrafficRate {
                upload: value.get("up").and_then(|v| v.as_u64()).unwrap_or(0),
                download: value.get("down").and_then(|v| v.as_u64()).unwrap_or(0),
            };
            crate::core::tray::record_tray_traffic(&app, rate.upload, rate.download);
            if main_window_active() {
                let _ = app.emit("mihomo-traffic", rate);
            }
        }
    }
}

async fn pump_memory(mut client: WsClient, app: AppHandle) -> Result<(), String> {
    loop {
        let text = client.next_text().await?;
        if !main_window_active() {
            continue;
        }
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(inuse) = value.get("inuse").and_then(|v| v.as_u64()) {
                let _ = app.emit("mihomo-memory", MihomoMemoryUsage { inuse });
            }
        }
    }
}

fn websocket_accept(key: &str) -> String {
    let mut hasher = Sha1::new();
    hasher.update(key.as_bytes());
    hasher.update(WEBSOCKET_GUID.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(hasher.finalize())
}

fn handshake_error(status: &str) -> String {
    t!("core.mihomoStream.streamHandshakeFailed", status = status)
}

fn handshake_eof_error() -> String {
    handshake_error("unexpected EOF")
}

fn random_bytes() -> [u8; 16] {
    *uuid::Uuid::new_v4().as_bytes()
}

struct WsClient {
    reader: BufReader<OwnedReadHalf>,
    writer: OwnedWriteHalf,
}

impl WsClient {
    async fn connect(port: u16, path: &str, secret: &str) -> Result<Self, String> {
        Self::connect_with_timeout(port, path, secret, FRAME_TIMEOUT).await
    }

    async fn connect_with_timeout(
        port: u16,
        path: &str,
        secret: &str,
        timeout: Duration,
    ) -> Result<Self, String> {
        tokio::time::timeout(timeout, Self::connect_inner(port, path, secret))
            .await
            .map_err(|_| t!("core.mihomoStream.streamConnectFailed", err = "timeout"))?
    }

    async fn connect_inner(port: u16, path: &str, secret: &str) -> Result<Self, String> {
        let stream = TcpStream::connect(("127.0.0.1", port))
            .await
            .map_err(|err| t!("core.mihomoStream.streamConnectFailed", err = err))?;
        let _ = stream.set_nodelay(true);
        let (read_half, mut write_half) = stream.into_split();
        let auth_header = if secret.is_empty() {
            String::new()
        } else {
            format!("Authorization: Bearer {secret}\r\n")
        };
        let key = base64::engine::general_purpose::STANDARD.encode(random_bytes());
        let expected_accept = websocket_accept(&key);
        let request = format!(
            "GET {path} HTTP/1.1\r\n\
             Host: 127.0.0.1:{port}\r\n\
             {auth_header}\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: {key}\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        );
        write_half
            .write_all(request.as_bytes())
            .await
            .map_err(|err| t!("core.mihomoStream.streamConnectFailed", err = err))?;
        write_half
            .flush()
            .await
            .map_err(|err| t!("core.mihomoStream.streamConnectFailed", err = err))?;

        let mut reader = BufReader::new(read_half);
        let status_line = read_http_line(&mut reader, MAX_HANDSHAKE_LINE_BYTES)
            .await?
            .ok_or_else(handshake_eof_error)?;
        let status_ok =
            status_line.starts_with("HTTP/1.1 101 ") || status_line.trim_end() == "HTTP/1.1 101";
        if !status_ok {
            return Err(handshake_error(status_line.trim()));
        }
        let mut total_bytes = status_line.len();
        let mut accept: Option<String> = None;
        loop {
            let line = read_http_line(&mut reader, MAX_HANDSHAKE_LINE_BYTES)
                .await?
                .ok_or_else(handshake_eof_error)?;
            total_bytes += line.len();
            if total_bytes > MAX_HANDSHAKE_TOTAL_BYTES {
                return Err(t!("core.mihomoStream.streamHandshakeHeadersTooLarge"));
            }
            if line == "\r\n" || line == "\n" {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.trim().eq_ignore_ascii_case("sec-websocket-accept") {
                    accept = Some(value.trim().to_string());
                }
            }
        }
        if accept.as_deref() != Some(expected_accept.as_str()) {
            return Err(t!("core.mihomoStream.streamHandshakeInvalidAccept"));
        }
        Ok(Self {
            reader,
            writer: write_half,
        })
    }

    async fn next_text(&mut self) -> Result<String, String> {
        loop {
            let (opcode, payload) =
                tokio::time::timeout(FRAME_TIMEOUT, read_frame(&mut self.reader))
                    .await
                    .map_err(|_| t!("core.mihomoStream.streamReadFailed", err = "timeout"))??;
            match opcode {
                0x1 => {
                    return String::from_utf8(payload).map_err(|_| {
                        t!("core.mihomoStream.streamReadFailed", err = "invalid utf-8")
                    });
                }
                0x8 => {
                    return Err(t!("core.mihomoStream.streamReadFailed", err = "closed"));
                }
                0x9 => {
                    write_masked_frame(&mut self.writer, 0xA, &payload).await?;
                }
                // Pong and binary frames carry no JSON payload consumed by these endpoints.
                0xA | 0x2 => continue,
                other => {
                    return Err(t!(
                        "core.mihomoStream.streamReadFailed",
                        err = format!("unsupported opcode {other}")
                    ));
                }
            }
        }
    }
}

async fn read_http_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    limit: usize,
) -> Result<Option<String>, String> {
    let mut line = Vec::new();
    loop {
        let available = reader
            .fill_buf()
            .await
            .map_err(|err| t!("core.mihomoStream.streamConnectFailed", err = err))?;
        if available.is_empty() {
            if line.is_empty() {
                return Ok(None);
            }
            return Err(handshake_eof_error());
        }
        if let Some(position) = available.iter().position(|&byte| byte == b'\n') {
            if line.len() + position + 1 > limit {
                return Err(t!("core.mihomoStream.streamHandshakeHeadersTooLarge"));
            }
            line.extend_from_slice(&available[..=position]);
            reader.consume(position + 1);
            return String::from_utf8(line)
                .map(Some)
                .map_err(|_| handshake_error("invalid header"));
        }
        let length = available.len();
        if line.len() + length > limit {
            return Err(t!("core.mihomoStream.streamHandshakeHeadersTooLarge"));
        }
        line.extend_from_slice(available);
        reader.consume(length);
    }
}

async fn read_frame<R: AsyncRead + Unpin>(reader: &mut R) -> Result<(u8, Vec<u8>), String> {
    let mut head = [0u8; 2];
    reader
        .read_exact(&mut head)
        .await
        .map_err(|err| t!("core.mihomoStream.streamReadFailed", err = err))?;
    let fin = head[0] & 0x80 != 0;
    if !fin {
        // Mihomo sends small unfragmented JSON frames; reject fragments instead
        // of silently dropping continuation frames.
        return Err(t!(
            "core.mihomoStream.streamReadFailed",
            err = "fragmented frame"
        ));
    }
    let opcode = head[0] & 0x0f;
    let masked = head[1] & 0x80 != 0;
    let mut len = u64::from(head[1] & 0x7f);
    if len == 126 {
        let mut buf = [0u8; 2];
        reader
            .read_exact(&mut buf)
            .await
            .map_err(|err| t!("core.mihomoStream.streamReadFailed", err = err))?;
        len = u64::from(u16::from_be_bytes(buf));
    } else if len == 127 {
        let mut buf = [0u8; 8];
        reader
            .read_exact(&mut buf)
            .await
            .map_err(|err| t!("core.mihomoStream.streamReadFailed", err = err))?;
        len = u64::from_be_bytes(buf);
    }
    if len > MAX_FRAME_BYTES as u64 {
        return Err(t!(
            "core.mihomoStream.streamReadFailed",
            err = "frame too large"
        ));
    }
    let mut mask = [0u8; 4];
    if masked {
        reader
            .read_exact(&mut mask)
            .await
            .map_err(|err| t!("core.mihomoStream.streamReadFailed", err = err))?;
    }
    let mut payload = vec![0u8; len as usize];
    reader
        .read_exact(&mut payload)
        .await
        .map_err(|err| t!("core.mihomoStream.streamReadFailed", err = err))?;
    if masked {
        for (index, byte) in payload.iter_mut().enumerate() {
            *byte ^= mask[index % 4];
        }
    }
    Ok((opcode, payload))
}

async fn write_masked_frame(
    writer: &mut OwnedWriteHalf,
    opcode: u8,
    payload: &[u8],
) -> Result<(), String> {
    // Control frames are limited to 125 bytes by RFC 6455.
    let len = payload.len().min(125);
    let random = random_bytes();
    let mask = [random[0], random[1], random[2], random[3]];
    let mut frame = Vec::with_capacity(len + 6);
    frame.push(0x80 | (opcode & 0x0f));
    frame.push(0x80 | (len as u8));
    frame.extend_from_slice(&mask);
    for (index, byte) in payload.iter().take(len).enumerate() {
        frame.push(byte ^ mask[index % 4]);
    }
    writer
        .write_all(&frame)
        .await
        .map_err(|err| t!("core.mihomoStream.streamReadFailed", err = err))?;
    writer
        .flush()
        .await
        .map_err(|err| t!("core.mihomoStream.streamReadFailed", err = err))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request_header<'a>(request: &'a str, name: &str) -> Option<&'a str> {
        request.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }

    #[tokio::test]
    async fn reads_unmasked_text_frames_and_rejects_oversized_ones() {
        // FIN + text frame, payload length 2, "hi"
        let frame = [0x81u8, 0x02, b'h', b'i'];
        let mut cursor: &[u8] = &frame;
        let (opcode, payload) = read_frame(&mut cursor).await.unwrap();
        assert_eq!(opcode, 0x1);
        assert_eq!(payload, b"hi");

        // 64-bit length header claiming more than MAX_FRAME_BYTES.
        let oversized = [0x81u8, 0x7f, 0, 0, 0, 0, 0, 0x20, 0, 0];
        let mut cursor: &[u8] = &oversized;
        assert!(read_frame(&mut cursor).await.is_err());

        // Fragmented frame (FIN=0) is rejected instead of silently dropped.
        let fragmented = [0x01u8, 0x02, b'h', b'i'];
        let mut cursor: &[u8] = &fragmented;
        assert!(read_frame(&mut cursor).await.is_err());
    }

    #[test]
    fn reconnect_delay_backs_off_and_caps() {
        assert_eq!(reconnect_delay(0), RECONNECT_DELAY);
        assert_eq!(reconnect_delay(1), RECONNECT_DELAY);
        assert_eq!(reconnect_delay(2), Duration::from_secs(1));
        assert_eq!(reconnect_delay(3), Duration::from_secs(2));
        assert_eq!(reconnect_delay(5), MAX_RECONNECT_DELAY);
        assert_eq!(reconnect_delay(10), MAX_RECONNECT_DELAY);
    }

    #[tokio::test]
    async fn replies_to_ping_with_pong_and_reports_close() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = vec![0u8; 1024];
            let read = socket.read(&mut request).await.unwrap();
            let request = String::from_utf8_lossy(&request[..read]).to_string();
            let key = request_header(&request, "sec-websocket-key").unwrap();
            let accept = websocket_accept(key);
            let mut response = Vec::new();
            response.extend_from_slice(
                format!(
                    "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
                )
                .as_bytes(),
            );
            // Ping with payload "x", then close after the pong comes back.
            response.extend_from_slice(&[0x89, 0x01, b'x']);
            socket.write_all(&response).await.unwrap();
            socket.flush().await.unwrap();

            let mut pong = [0u8; 7];
            socket.read_exact(&mut pong).await.unwrap();
            assert_eq!(pong[0] & 0x0f, 0xA);
            assert_eq!(pong[1] & 0x80, 0x80);
            assert_eq!(pong[1] & 0x7f, 1);
            let mask = [pong[2], pong[3], pong[4], pong[5]];
            assert_eq!(pong[6] ^ mask[0], b'x');

            socket.write_all(&[0x88, 0x00]).await.unwrap();
            socket.flush().await.unwrap();
        });

        let mut client = WsClient::connect(port, "/traffic", "secret").await.unwrap();
        let error = client
            .next_text()
            .await
            .expect_err("close frame must end the stream");
        assert!(error.contains("closed"), "{error}");
        server.await.unwrap();
    }

    #[tokio::test]
    async fn performs_websocket_handshake_and_reads_text_frame() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = vec![0u8; 1024];
            let read = socket.read(&mut request).await.unwrap();
            let request = String::from_utf8_lossy(&request[..read]).to_string();
            assert!(request.starts_with("GET /traffic HTTP/1.1\r\n"));
            assert_eq!(
                request_header(&request, "authorization"),
                Some("Bearer secret")
            );
            let key = request_header(&request, "sec-websocket-key").unwrap();
            let accept = websocket_accept(key);
            let payload = br#"{"up":5,"down":9}"#;
            let mut response = Vec::new();
            response.extend_from_slice(
                format!(
                    "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
                )
                .as_bytes(),
            );
            response.push(0x81);
            response.push(payload.len() as u8);
            response.extend_from_slice(payload);
            socket.write_all(&response).await.unwrap();
            socket.flush().await.unwrap();
        });

        let mut client = WsClient::connect(port, "/traffic", "secret").await.unwrap();
        let text = client.next_text().await.unwrap();
        assert_eq!(text, r#"{"up":5,"down":9}"#);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn rejects_handshake_with_invalid_accept_header() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = vec![0u8; 1024];
            let _ = socket.read(&mut request).await.unwrap();
            socket
                .write_all(
                    b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: wrong\r\n\r\n",
                )
                .await
                .unwrap();
        });

        assert!(WsClient::connect(port, "/traffic", "secret").await.is_err());
        server.await.unwrap();
    }

    #[tokio::test]
    async fn rejects_oversized_handshake_headers() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = vec![0u8; 1024];
            let _ = socket.read(&mut request).await.unwrap();
            let oversized = format!("X-Padding: {}\r\n", "a".repeat(MAX_HANDSHAKE_LINE_BYTES));
            let response = format!(
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n{oversized}\r\n"
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        });

        assert!(WsClient::connect(port, "/traffic", "secret").await.is_err());
        server.await.unwrap();
    }

    #[tokio::test]
    async fn times_out_when_handshake_stalls() {
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (_socket, _) = listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_secs(2)).await;
        });

        let err =
            WsClient::connect_with_timeout(port, "/traffic", "secret", Duration::from_millis(50))
                .await
                .err()
                .expect("stalled handshake must time out");
        assert!(err.contains("timeout"), "{err}");
        server.abort();
    }
}
