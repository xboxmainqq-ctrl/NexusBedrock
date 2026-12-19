//! NexoraRust — an independent Bedrock server implementation.

mod auth;
mod bedrock_database;
mod chunk;
mod chunk_section;
mod chunk_state;
mod entity_nbt;
mod codec;
mod compression;
mod level_dat;
mod leveldb;
mod login;
mod login_auth;
mod nbt;
mod nethernet;
mod network_settings;
mod palette;
mod sdp;
mod server;
mod server_identity;
mod sessions;
mod signaling;
mod status;
mod subchunk;
mod webrtc_transport;
mod world;
mod world_storage;

#[tokio::main]
async fn main() {
    if let Err(error) = server::run().await {
        eprintln!("NexoraRust failed: {error}");
        std::process::exit(1);
    }
}
