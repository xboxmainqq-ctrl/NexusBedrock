//! Small diagnostic HTTP endpoint for local development.
//!
//! This is deliberately NOT the NetherNet signaling endpoint. In particular,
//! /v1/join is not exposed until real WebRTC signaling is implemented.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

use crate::server::{TARGET_GAME_VERSION, TARGET_PROTOCOL_VERSION};

const MAX_HEADER_BYTES: usize = 8 * 1024;

pub fn run() -> io::Result<()> {
    let address = std::env::var("NEXORA_STATUS_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:19133".to_string());
    let address: SocketAddr = address.parse().map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid NEXORA_STATUS_ADDR: {error}"),
        )
    })?;

    let listener = TcpListener::bind(address)?;
    println!("Diagnostic HTTP endpoint: http://{address}/status");
    println!("Health check: http://{address}/health");
    println!("This endpoint does not accept Minecraft clients.");

    for incoming in listener.incoming() {
        match incoming {
            Ok(stream) => {
                if let Err(error) = handle_connection(stream) {
                    eprintln!("Status request failed: {error}");
                }
            }
            Err(error) => eprintln!("Incoming status connection failed: {error}"),
        }
    }

    Ok(())
}

fn handle_connection(mut stream: TcpStream) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;

    let mut request = Vec::with_capacity(1024);
    let mut chunk = [0_u8; 1024];

    while request.len() < MAX_HEADER_BYTES {
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        request.extend_from_slice(&chunk[..read]);
        if request.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
    }

    if request.len() >= MAX_HEADER_BYTES
        && !request.windows(4).any(|window| window == b"\r\n\r\n")
    {
        return write_response(
            &mut stream,
            "431 Request Header Fields Too Large",
            "text/plain",
            "headers too large",
        );
    }

    if !request.windows(4).any(|window| window == b"\r\n\r\n") {
        return write_response(
            &mut stream,
            "400 Bad Request",
            "text/plain",
            "incomplete request headers",
        );
    }

    let request_text = String::from_utf8_lossy(&request);
    let Some(request_line) = request_text.lines().next() else {
        return write_response(
            &mut stream,
            "400 Bad Request",
            "text/plain",
            "missing request line",
        );
    };

    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let path = parts.next().unwrap_or_default();
    let version = parts.next().unwrap_or_default();

    if version != "HTTP/1.0" && version != "HTTP/1.1" {
        return write_response(
            &mut stream,
            "400 Bad Request",
            "text/plain",
            "invalid HTTP version",
        );
    }

    if method != "GET" {
        return write_response(
            &mut stream,
            "405 Method Not Allowed",
            "text/plain",
            "only GET is supported",
        );
    }

    match path {
        "/health" => {
            write_response(&mut stream, "200 OK", "application/json", r#"{"ok":true}"#)
        }
        "/status" => {
            let body = status_json();
            write_response(&mut stream, "200 OK", "application/json", &body)
        }
        // Do not return 2xx for /v1/join: Bedrock interprets that as
        // NetherNet support and proceeds to a WebRTC handshake we lack.
        _ => write_response(&mut stream, "404 Not Found", "text/plain", "not found"),
    }
}

fn status_json() -> String {
    format!(
        concat!(
            "{{",
            "\"name\":\"NexoraRust\",",
            "\"version\":\"{}\",",
            "\"protocol\":{},",
            "\"players\":0,",
            "\"maxPlayers\":10,",
            "\"nethernetSignaling\":false,",
            "\"gameplayTransport\":false,",
            "\"acceptsGameClients\":false",
            "}}"
        ),
        TARGET_GAME_VERSION,
        TARGET_PROTOCOL_VERSION
    )
}

fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &str,
) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send_request(path: &str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();

        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            handle_connection(stream).unwrap();
        });

        let mut client = TcpStream::connect(address).unwrap();
        let request = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n");
        client.write_all(request.as_bytes()).unwrap();

        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        server.join().unwrap();
        response
    }

    #[test]
    fn status_json_is_explicit_about_missing_transport() {
        let body = status_json();

        assert!(body.contains("\"nethernetSignaling\":false"));
        assert!(body.contains("\"acceptsGameClients\":false"));
        assert!(body.contains("\"version\":\"1.26.60\""));
        assert!(body.contains("\"protocol\":2225"));
    }

    #[test]
    fn health_endpoint_returns_ok() {
        let response = send_request("/health");
        assert!(response.starts_with("HTTP/1.1 200 OK"));
        assert!(response.ends_with(r#"{"ok":true}"#));
    }

    #[test]
    fn join_endpoint_is_not_advertised_before_webrtc_exists() {
        let response = send_request("/v1/join");
        assert!(response.starts_with("HTTP/1.1 404 Not Found"));
    }
}
