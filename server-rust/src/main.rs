//! NexoraRust — an independent Bedrock server implementation.

mod auth;
mod codec;
mod chunk;
mod compression;
mod login;
mod login_auth;
mod leveldb;
mod nethernet;
mod network_settings;
mod sdp;
mod server;
mod server_identity;
mod sessions;
mod signaling;
mod status;
mod webrtc_transport;
mod world;

#[tokio::main]
async fn main() {
    if let Err(error) = server::run().await {
        eprintln!("NexoraRust failed: {error}");
        std::process::exit(1);
    }
}
