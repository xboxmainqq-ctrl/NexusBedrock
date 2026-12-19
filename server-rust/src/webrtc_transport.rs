//! WebRTC peer-connection construction for the future NetherNet transport.
//!
//! This is deliberately not exposed as a working Bedrock endpoint yet.
//! NetherNet signaling, identity verification, ICE gathering policy, and
//! the two protocol-specific data channels must be completed before use.

use std::sync::Arc;

use webrtc::peer_connection::{
    PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler,
    RTCConfigurationBuilder,
};

#[derive(Clone)]
struct NexoraPeerEvents;

impl PeerConnectionEventHandler for NexoraPeerEvents {}

/// Build a WebRTC peer connection bound to an ephemeral UDP port.
///
/// The caller must run inside a Tokio runtime. This function only creates the
/// WebRTC transport object; it does not accept an SDP offer or authenticate a
/// Minecraft client.
pub async fn build_peer_connection(
) -> Result<impl PeerConnection, Box<dyn std::error::Error + Send + Sync>> {
    let configuration = RTCConfigurationBuilder::default().build();

    let peer = PeerConnectionBuilder::new()
        .with_configuration(configuration)
        .with_handler(Arc::new(NexoraPeerEvents))
        .with_udp_addrs(vec!["0.0.0.0:0"])
        .build()
        .await?;

    Ok(peer)
}
