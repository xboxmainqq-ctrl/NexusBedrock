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
            let body = format!(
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
            );
            write_response(&mut stream, "200 OK", "application/json", &body)
        }
        // Do not return 2xx for /v1/join: Bedrock interprets that as
        // NetherNet support and proceeds to a WebRTC handshake we lack.
        _ => write_response(&mut stream, "404 Not Found", "text/plain", "not found"),
    }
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

    #[test]
    fn status_json_is_explicit_about_missing_transport() {
        let body = format!(
            r#"{{"name":"NexoraRust","version":"{}","protocol":{},"players":0,"maxPlayers":10,"nethernetSignaling":false,"gameplayTransport":false,"acceptsGameClients":false}}"#,
            TARGET_GAME_VERSION,
            TARGET_PROTOCOL_VERSION
        );

        assert!(body.contains("\"nethernetSignaling\":false"));
        assert!(body.contains("\"acceptsGameClients\":false"));
    }
}
