//! WebRTC peer connections and NetherNet data-channel ingestion.
//!
//! This module accepts the two named NetherNet data channels and applies the
//! protocol framing layer. It deliberately stops before Bedrock packet
//! dispatch: signaling, identity verification, and login are still required.

use std::sync::Arc;

use webrtc::data_channel::{DataChannel, DataChannelEvent};
use webrtc::peer_connection::{
    PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCConfigurationBuilder,
};

use crate::codec::decode_packet_batch;
use crate::compression::decode_batch;
use crate::nethernet::{decode_unreliable, ReliableReassembler};

const RELIABLE_CHANNEL: &str = "ReliableDataChannel";
const UNRELIABLE_CHANNEL: &str = "UnreliableDataChannel";

#[derive(Clone)]
struct NexoraPeerEvents;

#[async_trait::async_trait]
impl PeerConnectionEventHandler for NexoraPeerEvents {
    async fn on_data_channel(&self, channel: Arc<dyn DataChannel>) {
        tokio::spawn(async move {
            let label = match channel.label().await {
                Ok(label) => label,
                Err(error) => {
                    eprintln!("NetherNet: cannot read data-channel label: {error}");
                    return;
                }
            };

            let is_reliable = match label.as_str() {
                RELIABLE_CHANNEL => true,
                UNRELIABLE_CHANNEL => false,
                _ => {
                    eprintln!("NetherNet: rejecting unexpected data channel '{label}'");
                    let _ = channel.close().await;
                    return;
                }
            };

            println!("NetherNet: {label} accepted; waiting for channel events");
            let mut reliable = ReliableReassembler::default();

            while let Some(event) = channel.poll().await {
                match event {
                    DataChannelEvent::OnOpen => {
                        println!("NetherNet: {label} opened");
                    }
                    DataChannelEvent::OnMessage(message) => {
                        if message.is_string {
                            eprintln!("NetherNet: ignoring text message on {label}");
                            continue;
                        }

                        let decoded = if is_reliable {
                            reliable.push(message.data.as_ref())
                        } else {
                            decode_unreliable(message.data.as_ref()).map(Some)
                        };

                        match decoded {
                            Ok(Some(batch)) => {
                                match decode_batch(&batch) {
                                    Ok(decompressed) => match decode_packet_batch(&decompressed) {
                                        Ok(packets) => {
                                            let ids: Vec<u32> = packets
                                                .iter()
                                                .take(8)
                                                .map(|packet| packet.id)
                                                .collect();
                                            println!(
                                                "NetherNet: decoded {} Bedrock packets from {label}; first IDs: {ids:?}",
                                                packets.len()
                                            );
                                        }
                                        Err(error) => {
                                            eprintln!(
                                                "NetherNet: invalid packet batch on {label}: {error}"
                                            );
                                        }
                                    },
                                    Err(error) => {
                                        eprintln!(
                                            "NetherNet: invalid compressed batch on {label}: {error}"
                                        );
                                    }
                                }
                            }
                            Ok(None) => {}
                            Err(error) => {
                                eprintln!("NetherNet: invalid frame on {label}: {error}");
                                if is_reliable {
                                    reliable.reset();
                                }
                            }
                        }
                    }
                    DataChannelEvent::OnError => {
                        eprintln!("NetherNet: data-channel error on {label}");
                    }
                    DataChannelEvent::OnClosing => {
                        println!("NetherNet: {label} is closing");
                    }
                    DataChannelEvent::OnClose => {
                        println!("NetherNet: {label} closed");
                        break;
                    }
                    _ => {}
                }
            }
        });
    }
}

/// Build a WebRTC peer connection bound to an ephemeral UDP port.
///
/// The caller must run inside a Tokio runtime. Incoming data channels are
/// validated by label and their NetherNet framing is decoded. This function
/// does not accept an SDP offer or authenticate a Minecraft client.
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
