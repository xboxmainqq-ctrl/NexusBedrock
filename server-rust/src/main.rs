//! NexoraRust — an independent Bedrock server implementation.

mod auth;
mod bedrock_database;
mod block_state_updater;
mod block_ticks;
mod block_update_scheduler;
mod chunk;
mod chunk_section;
mod chunk_state;
mod codec;
mod compression;
mod entity_nbt;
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
