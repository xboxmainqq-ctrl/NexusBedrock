//! WebRTC peer connections and NetherNet data-channel ingestion.
//!
//! This module accepts the two named NetherNet data channels and applies the
//! protocol framing layer. It deliberately stops before Bedrock packet
//! dispatch: signaling, identity verification, and login are still required.

use std::sync::Arc;

use bytes::BytesMut;
use tokio::sync::{mpsc, Notify};
use webrtc::data_channel::{DataChannel, DataChannelEvent};
use webrtc::peer_connection::{
    PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCBundlePolicy,
    RTCConfigurationBuilder, RTCIceGatheringState, RTCPeerConnectionState, RTCSessionDescription,
};

use crate::auth::verify_client_identity;
use crate::codec::{decode_packet_batch, encode_packet_batch};
use crate::compression::{decode_batch, encode_batch_with_algorithm, BatchCompressionAlgorithm};
use crate::login::{decode_login_packet, parse_connection_request};
use crate::nethernet::{decode_unreliable, ReliableReassembler};
use crate::network_settings::{NetworkSettings, NetworkSettingsRequest};
use crate::sdp::{inspect_sdp, parse_client_identity};
use crate::server_identity::ServerIdentity;

const RELIABLE_CHANNEL: &str = "ReliableDataChannel";
const UNRELIABLE_CHANNEL: &str = "UnreliableDataChannel";
const TARGET_PROTOCOL_VERSION: i32 = 2225;

#[derive(Clone)]
struct NexoraPeerEvents {
    gathering_complete: Arc<Notify>,
    network_id: String,
    cleanup: mpsc::UnboundedSender<String>,
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for NexoraPeerEvents {
    async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
        if state == RTCIceGatheringState::Complete {
            self.gathering_complete.notify_one();
        }
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        if matches!(
            state,
            RTCPeerConnectionState::Failed | RTCPeerConnectionState::Closed
        ) {
            let _ = self.cleanup.send(self.network_id.clone());
        }
    }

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
            let mut network_settings_sent = false;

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
                            Ok(Some(batch)) => match decode_batch(&batch) {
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

                                        if is_reliable {
                                            for packet in packets {
                                                if packet.id == crate::network_settings::REQUEST_NETWORK_SETTINGS_PACKET_ID {
                                                    if network_settings_sent {
                                                        eprintln!("NetherNet: duplicate RequestNetworkSettings packet");
                                                        let _ = channel.close().await;
                                                        return;
                                                    }
                                                    let request = match NetworkSettingsRequest::decode(&packet) {
                                                        Ok(request) => request,
                                                        Err(error) => {
                                                            eprintln!("NetherNet: invalid RequestNetworkSettings packet: {error}");
                                                            let _ = channel.close().await;
                                                            return;
                                                        }
                                                    };
                                                    if !request.is_compatible_with(TARGET_PROTOCOL_VERSION) {
                                                        eprintln!(
                                                            "NetherNet: client protocol {} does not match server protocol {}",
                                                            request.client_protocol_version,
                                                            TARGET_PROTOCOL_VERSION
                                                        );
                                                        let _ = channel.close().await;
                                                        return;
                                                    }

                                                    let settings_batch = match encode_packet_batch(&[NetworkSettings::default().to_packet()]) {
                                                        Ok(batch) => batch,
                                                        Err(error) => {
                                                            eprintln!("NetherNet: cannot encode NetworkSettings packet: {error}");
                                                            let _ = channel.close().await;
                                                            return;
                                                        }
                                                    };
                                                    let response = match encode_batch_with_algorithm(
                                                        &settings_batch,
                                                        0,
                                                        BatchCompressionAlgorithm::None,
                                                    ) {
                                                        Ok(response) => response,
                                                        Err(error) => {
                                                            eprintln!("NetherNet: cannot frame NetworkSettings response: {error}");
                                                            let _ = channel.close().await;
                                                            return;
                                                        }
                                                    };
                                                    if let Err(error) = channel.send(BytesMut::from(response.as_slice())).await {
                                                        eprintln!("NetherNet: cannot send NetworkSettings response: {error}");
                                                        let _ = channel.close().await;
                                                        return;
                                                    }
                                                    network_settings_sent = true;
                                                    println!("NetherNet: sent NetworkSettings (protocol {TARGET_PROTOCOL_VERSION})");
                                                } else if packet.id == crate::login::LOGIN_PACKET_ID {
                                                    if !network_settings_sent {
                                                        eprintln!("NetherNet: Login arrived before RequestNetworkSettings negotiation");
                                                        let _ = channel.close().await;
                                                        return;
                                                    }
                                                    match decode_login_packet(&packet) {
                                                        Ok(login) if login.client_protocol_version == TARGET_PROTOCOL_VERSION => {
                                                            match parse_connection_request(&login.connection_request) {
                                                                Ok(request) => {
                                                                    if request.authentication_type == 1 {
                                                                        eprintln!("NetherNet: guest authentication is not supported");
                                                                        let _ = channel.close().await;
                                                                        return;
                                                                    }
                                                                    if request.multiplayer_token.is_empty() {
                                                                        let now = std::time::SystemTime::now()
                                                                            .duration_since(std::time::UNIX_EPOCH)
                                                                            .map(|duration| duration.as_secs())
                                                                            .unwrap_or(0);
                                                                        match crate::login_auth::verify_legacy_login(&request, now) {
                                                                            Ok(identity) => {
                                                                                println!(
                                                                                    "NetherNet: legacy Login cryptographic checks passed (Xbox authenticated: {})",
                                                                                    identity.xbox_authenticated
                                                                                );
                                                                            }
                                                                            Err(error) => {
                                                                                eprintln!("NetherNet: legacy Login authentication failed: {error}");
                                                                                let _ = channel.close().await;
                                                                                return;
                                                                            }
                                                                        }
                                                                    } else {
                                                                        println!(
                                                                            "NetherNet: modern multiplayer-token Login parsed ({} certificate entries); trusted multiplayer-token verification is pending",
                                                                            request.certificate_chain.len()
                                                                        );
                                                                    }
                                                                }
                                                                Err(error) => {
                                                                    eprintln!("NetherNet: invalid Login connection request: {error}");
                                                                    let _ = channel.close().await;
                                                                    return;
                                                                }
                                                            }
                                                        }
                                                        Ok(login) => {
                                                            eprintln!("NetherNet: Login protocol {} does not match server protocol {}", login.client_protocol_version, TARGET_PROTOCOL_VERSION);
                                                            let _ = channel.close().await;
                                                            return;
                                                        }
                                                        Err(error) => {
                                                            eprintln!("NetherNet: invalid Login packet: {error}");
                                                            let _ = channel.close().await;
                                                            return;
                                                        }
                                                    }
                                                }
                                            }
                                        }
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
                            },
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
    network_id: String,
    cleanup: mpsc::UnboundedSender<String>,
) -> Result<(Arc<dyn PeerConnection>, Arc<Notify>), Box<dyn std::error::Error + Send + Sync>> {
    let configuration = RTCConfigurationBuilder::default()
        .with_bundle_policy(RTCBundlePolicy::MaxBundle)
        .build();
    let gathering_complete = Arc::new(Notify::new());

    let peer = PeerConnectionBuilder::new()
        .with_configuration(configuration)
        .with_handler(Arc::new(NexoraPeerEvents {
            gathering_complete: gathering_complete.clone(),
            network_id,
            cleanup,
        }))
        .with_udp_addrs(vec!["0.0.0.0:0"])
        .build()
        .await?;

    Ok((Arc::new(peer), gathering_complete))
}

/// Authenticate a NetherNet offer, negotiate a WebRTC answer, wait for complete
/// non-trickle ICE gathering, and attach the server's signed identity.
///
/// The caller must provide JWKS fetched from the configured trusted Minecraft
/// authorization service. No token-provided key URL is ever followed.
pub async fn create_authenticated_answer(
    peer: &(impl PeerConnection + ?Sized),
    gathering_complete: &Notify,
    offer_sdp: &str,
    server_identity: &ServerIdentity,
    trusted_jwks_json: &str,
    expected_issuer: &str,
    expected_audience: &str,
    now_unix: u64,
) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    let inspected_offer = inspect_sdp(offer_sdp.as_bytes())?;
    let encoded_identity = inspected_offer
        .identity
        .as_deref()
        .ok_or("NetherNet offer has no identity assertion")?;
    let client_identity = parse_client_identity(encoded_identity)?;
    verify_client_identity(
        &client_identity,
        &inspected_offer.fingerprints,
        trusted_jwks_json,
        expected_issuer,
        expected_audience,
        now_unix,
    )?;

    let remote_offer = RTCSessionDescription::offer(inspected_offer.without_identity)?;
    peer.set_remote_description(remote_offer).await?;

    let answer = peer.create_answer(None).await?;
    let gathering_finished = gathering_complete.notified();
    tokio::pin!(gathering_finished);
    peer.set_local_description(answer).await?;
    tokio::time::timeout(std::time::Duration::from_secs(20), gathering_finished)
        .await
        .map_err(|_| "ICE gathering timed out")?;

    let local_answer = peer
        .local_description()
        .await
        .ok_or("WebRTC did not produce a local SDP answer")?;
    let inspected_answer = inspect_sdp(local_answer.sdp.as_bytes())?;
    if inspected_answer.identity.is_some() {
        return Err("WebRTC answer unexpectedly already contains an identity".into());
    }
    let identity_value =
        server_identity.identity_value(&inspected_answer.fingerprints, now_unix)?;
    insert_identity_attribute(&local_answer.sdp, &identity_value)
        .map_err(|error| -> Box<dyn std::error::Error + Send + Sync> { error.into() })
}

fn insert_identity_attribute(sdp: &str, identity: &str) -> Result<String, &'static str> {
    if identity.is_empty() || identity.bytes().any(|byte| byte.is_ascii_whitespace()) {
        return Err("invalid server identity value");
    }
    let insertion = sdp.find("m=").ok_or("SDP answer has no media section")?;
    let mut answer = String::with_capacity(sdp.len() + identity.len() + 16);
    answer.push_str(&sdp[..insertion]);
    answer.push_str("a=identity:");
    answer.push_str(identity);
    answer.push_str("\r\n");
    answer.push_str(&sdp[insertion..]);
    Ok(answer)
}

#[cfg(test)]
mod answer_sdp_tests {
    use super::*;

    #[test]
    fn identity_attribute_is_inserted_before_media_sections() {
        let sdp = "v=0\r\ns=-\r\nt=0 0\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n";
        let result = insert_identity_attribute(sdp, "signed-value").unwrap();
        assert!(result.contains("t=0 0\r\na=identity:signed-value\r\nm="));
    }

    #[test]
    fn rejects_whitespace_in_identity_attribute() {
        let sdp = "v=0\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n";
        assert!(insert_identity_attribute(sdp, "bad value").is_err());
    }
}
