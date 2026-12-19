//! Bounded HTTP signaling for authenticated NetherNet sessions.

use std::{
    error::Error,
    io,
    net::SocketAddr,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{mpsc, Semaphore},
    time::{timeout, Duration},
};

use crate::{
    server::{TARGET_GAME_VERSION, TARGET_PROTOCOL_VERSION},
    server_identity::ServerIdentity,
    sessions::{SessionInsertError, SessionRegistry, DEFAULT_MAX_SESSIONS},
    webrtc_transport::{build_peer_connection, create_authenticated_answer},
};

const MAX_HEADER_BYTES: usize = 8 * 1024;
const MAX_SDP_BYTES: usize = 256 * 1024;
const MAX_CONNECTIONS: usize = 32;

struct SignalingState {
    identity: ServerIdentity,
    trusted_jwks: String,
    issuer: String,
    audience: String,
    sessions: Arc<SessionRegistry>,
    cleanup: mpsc::UnboundedSender<String>,
}

struct HttpRequest {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

fn required_env(name: &str) -> io::Result<String> {
    std::env::var(name).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("missing required environment variable {name}"),
        )
    })
}

fn load_state() -> Result<Option<(SocketAddr, Arc<SignalingState>)>, Box<dyn Error + Send + Sync>> {
    let names = [
        "NEXORA_SIGNALING_ADDR",
        "NEXORA_AUTH_JWKS_FILE",
        "NEXORA_AUTH_ISSUER",
        "NEXORA_AUTH_AUDIENCE",
        "NEXORA_IDENTITY_KEY_FILE",
        "NEXORA_IDENTITY_DOMAIN",
    ];
    let configured = names
        .iter()
        .filter(|name| std::env::var(name).is_ok())
        .count();
    if configured == 0 {
        return Ok(None);
    }
    if configured != names.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "signaling configuration is incomplete; configure all NEXORA_SIGNALING_* and identity/auth variables",
        )
        .into());
    }

    let address: SocketAddr = required_env("NEXORA_SIGNALING_ADDR")?.parse()?;
    let jwks_path = required_env("NEXORA_AUTH_JWKS_FILE")?;
    let jwks = std::fs::read_to_string(jwks_path)?;
    if jwks.len() > 1024 * 1024 {
        return Err(
            io::Error::new(io::ErrorKind::InvalidData, "trusted JWKS exceeds 1 MiB").into(),
        );
    }
    let identity = ServerIdentity::load_pkcs8_der(
        required_env("NEXORA_IDENTITY_KEY_FILE")?,
        required_env("NEXORA_IDENTITY_DOMAIN")?,
    )?;
    let (cleanup, mut cleanup_rx) = mpsc::unbounded_channel::<String>();
    let sessions = Arc::new(SessionRegistry::new(DEFAULT_MAX_SESSIONS));
    let cleanup_sessions = Arc::clone(&sessions);
    tokio::spawn(async move {
        while let Some(network_id) = cleanup_rx.recv().await {
            cleanup_sessions.remove_and_close(&network_id).await;
        }
    });

    Ok(Some((
        address,
        Arc::new(SignalingState {
            identity,
            trusted_jwks: jwks,
            issuer: required_env("NEXORA_AUTH_ISSUER")?,
            audience: required_env("NEXORA_AUTH_AUDIENCE")?,
            sessions,
            cleanup,
        }),
    )))
}

pub async fn run() -> Result<bool, Box<dyn Error + Send + Sync>> {
    let Some((address, state)) = load_state()? else {
        return Ok(false);
    };
    let listener = TcpListener::bind(address).await?;
    let permits = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    println!("NetherNet signaling endpoint listening on http://{address}/v1/join");

    loop {
        let (stream, _) = listener.accept().await?;
        let permit = match Arc::clone(&permits).try_acquire_owned() {
            Ok(permit) => permit,
            Err(_) => {
                tokio::spawn(async move {
                    let mut stream = stream;
                    let _ = write_response(
                        &mut stream,
                        "503 Service Unavailable",
                        "text/plain",
                        "busy",
                    )
                    .await;
                });
                continue;
            }
        };
        let state = Arc::clone(&state);
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(error) = handle_connection(stream, state).await {
                eprintln!("NetherNet signaling request failed: {error}");
            }
        });
    }
}

async fn handle_connection(
    mut stream: TcpStream,
    state: Arc<SignalingState>,
) -> Result<(), Box<dyn Error + Send + Sync>> {
    let request = timeout(Duration::from_secs(3), read_request(&mut stream)).await??;
    match (request.method.as_str(), request.target.as_str()) {
        ("GET", "/v1/join") => {
            if !request.body.is_empty() {
                return write_response(
                    &mut stream,
                    "400 Bad Request",
                    "text/plain",
                    "GET body is not supported",
                )
                .await;
            }
            let metadata = serde_json::json!({
                "name": "NexoraRust",
                "protocol": TARGET_PROTOCOL_VERSION,
                "version": TARGET_GAME_VERSION,
                "level": "Nexora",
                "players": state.sessions.len().await,
                "maxPlayers": DEFAULT_MAX_SESSIONS,
                "gameType": "Survival"
            });
            let body = serde_json::to_string(&metadata)?;
            write_response(&mut stream, "200 OK", "application/json", &body).await
        }
        ("POST", target) if target.starts_with("/v1/join/") => {
            let network_id = &target["/v1/join/".len()..];
            if network_id.is_empty()
                || network_id.len() > 256
                || network_id
                    .bytes()
                    .any(|byte| byte.is_ascii_control() || byte == b'/' || byte == b'?')
            {
                return write_response(
                    &mut stream,
                    "400 Bad Request",
                    "text/plain",
                    "invalid network ID",
                )
                .await;
            }
            if !request.header("Content-Type").is_some_and(|value| {
                value
                    .split(';')
                    .next()
                    .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("application/sdp"))
            }) {
                return write_response(
                    &mut stream,
                    "415 Unsupported Media Type",
                    "text/plain",
                    "expected application/sdp",
                )
                .await;
            }
            if request.body.is_empty() || request.body.len() > MAX_SDP_BYTES {
                return write_response(
                    &mut stream,
                    "413 Content Too Large",
                    "text/plain",
                    "invalid SDP body size",
                )
                .await;
            }
            let offer = match std::str::from_utf8(&request.body) {
                Ok(offer) => offer,
                Err(_) => {
                    return write_response(
                        &mut stream,
                        "400 Bad Request",
                        "text/plain",
                        "SDP must be UTF-8",
                    )
                    .await;
                }
            };

            let (peer, gathering) =
                match build_peer_connection(network_id.to_owned(), state.cleanup.clone()).await {
                    Ok(peer) => peer,
                    Err(error) => {
                        eprintln!("Cannot build WebRTC peer: {error}");
                        return write_response(
                            &mut stream,
                            "500 Internal Server Error",
                            "text/plain",
                            "WebRTC initialization failed",
                        )
                        .await;
                    }
                };
            let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
            let answer = match create_authenticated_answer(
                peer.as_ref(),
                gathering.as_ref(),
                offer,
                &state.identity,
                &state.trusted_jwks,
                &state.issuer,
                &state.audience,
                now,
            )
            .await
            {
                Ok(answer) => answer,
                Err(error) => {
                    let _ = peer.close().await;
                    eprintln!("Rejected NetherNet offer: {error}");
                    return write_response(
                        &mut stream,
                        "400 Bad Request",
                        "text/plain",
                        "invalid or unauthorized SDP offer",
                    )
                    .await;
                }
            };

            if let Err(error) = state
                .sessions
                .insert(network_id.to_owned(), Arc::clone(&peer), gathering)
                .await
            {
                let _ = peer.close().await;
                let (status, message) = match error {
                    SessionInsertError::DuplicateNetworkId => {
                        ("409 Conflict", "network ID already active")
                    }
                    SessionInsertError::CapacityReached => {
                        ("503 Service Unavailable", "server is full")
                    }
                    SessionInsertError::InvalidNetworkId => {
                        ("400 Bad Request", "invalid network ID")
                    }
                };
                return write_response(&mut stream, status, "text/plain", message).await;
            }

            if let Err(error) =
                write_response(&mut stream, "200 OK", "application/sdp", &answer).await
            {
                state.sessions.remove_and_close(network_id).await;
                return Err(error);
            }
            Ok(())
        }
        ("GET", _) | ("POST", _) => {
            write_response(&mut stream, "404 Not Found", "text/plain", "not found").await
        }
        _ => {
            write_response(
                &mut stream,
                "405 Method Not Allowed",
                "text/plain",
                "method not allowed",
            )
            .await
        }
    }
}

async fn read_request(stream: &mut TcpStream) -> io::Result<HttpRequest> {
    let mut received = Vec::with_capacity(2048);
    let mut chunk = [0u8; 1024];
    let header_end;
    loop {
        if received.len() >= MAX_HEADER_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "HTTP headers too large",
            ));
        }
        let count = stream.read(&mut chunk).await?;
        if count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "incomplete HTTP headers",
            ));
        }
        received.extend_from_slice(&chunk[..count]);
        if let Some(position) = received.windows(4).position(|window| window == b"\r\n\r\n") {
            header_end = position + 4;
            break;
        }
    }

    let header_text = std::str::from_utf8(&received[..header_end - 4])
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "HTTP headers are not UTF-8"))?;
    let mut lines = header_text.split("\r\n");
    let request_line = lines.next().unwrap_or_default();
    let mut parts = request_line.split_ascii_whitespace();
    let method = parts.next().unwrap_or_default();
    let target = parts.next().unwrap_or_default();
    let version = parts.next().unwrap_or_default();
    if method.is_empty()
        || target.is_empty()
        || (version != "HTTP/1.0" && version != "HTTP/1.1")
        || parts.next().is_some()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid HTTP request line",
        ));
    }

    let mut headers = Vec::new();
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "malformed HTTP header",
            ));
        };
        if name.is_empty()
            || name
                .bytes()
                .any(|byte| !byte.is_ascii_alphanumeric() && byte != b'-')
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid HTTP header name",
            ));
        }
        headers.push((name.to_owned(), value.trim().to_owned()));
    }
    if headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .count()
        > 1
        || headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("transfer-encoding")
                && !value.eq_ignore_ascii_case("identity")
        })
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "ambiguous HTTP body framing",
        ));
    }
    let content_length = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .map(|(_, value)| value.parse::<usize>())
        .transpose()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid Content-Length"))?
        .unwrap_or(0);
    if content_length > MAX_SDP_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "HTTP body too large",
        ));
    }

    let already_read = received.len() - header_end;
    if already_read > content_length {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unexpected bytes after HTTP body",
        ));
    }
    let mut body = received[header_end..].to_vec();
    body.resize(content_length, 0);
    let mut offset = already_read;
    while offset < content_length {
        let count = stream.read(&mut body[offset..]).await?;
        if count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "incomplete HTTP body",
            ));
        }
        offset += count;
    }

    Ok(HttpRequest {
        method: method.to_owned(),
        target: target.to_owned(),
        headers,
        body,
    })
}

async fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &str,
) -> Result<(), Box<dyn Error + Send + Sync>> {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    timeout(
        Duration::from_secs(3),
        stream.write_all(response.as_bytes()),
    )
    .await
    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "HTTP response write timed out"))??;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rejects_invalid_content_length() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            read_request(&mut stream).await
        });
        let mut client = TcpStream::connect(address).await.unwrap();
        client
            .write_all(b"POST /v1/join/id HTTP/1.1\r\nContent-Length: nope\r\n\r\n")
            .await
            .unwrap();
        assert!(server.await.unwrap().is_err());
    }

    #[tokio::test]
    async fn reads_bounded_sdp_request_body() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            read_request(&mut stream).await.unwrap()
        });
        let mut client = TcpStream::connect(address).await.unwrap();
        client
            .write_all(b"POST /v1/join/id HTTP/1.1\r\nContent-Type: application/sdp\r\nContent-Length: 4\r\n\r\noffer")
            .await
            .unwrap();
        let request = server.await.unwrap();
        assert_eq!(request.body, b"offer");
        assert_eq!(request.target, "/v1/join/id");
    }
}
