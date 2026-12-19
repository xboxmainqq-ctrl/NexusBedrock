//! NexoraRust — an independent Bedrock server implementation.

mod codec;
mod compression;
mod nethernet;
mod network_settings;
mod sdp;
mod server;
mod status;
mod webrtc_transport;

fn main() {
    if let Err(error) = server::run() {
        eprintln!("NexoraRust failed: {error}");
        std::process::exit(1);
    }
}
