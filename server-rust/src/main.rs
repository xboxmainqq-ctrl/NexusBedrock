//! NexoraRust — an independent Bedrock server implementation.

mod codec;
mod compression;
mod nethernet;
mod server;
mod status;

fn main() {
    if let Err(error) = server::run() {
        eprintln!("NexoraRust failed: {error}");
        std::process::exit(1);
    }
}
