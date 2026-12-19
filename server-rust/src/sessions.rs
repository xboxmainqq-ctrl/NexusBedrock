//! Bounded storage for active NetherNet/WebRTC peer sessions.
//!
//! Network IDs are treated as opaque path-component strings: they are never
//! parsed as numbers or assigned protocol-specific meaning here.

use std::{collections::HashMap, sync::Arc};

use tokio::sync::{Notify, RwLock};
use webrtc::peer_connection::PeerConnection;

pub const DEFAULT_MAX_SESSIONS: usize = 10;
pub const MAX_NETWORK_ID_BYTES: usize = 256;

pub struct PeerSession {
    pub peer: Arc<dyn PeerConnection>,
    pub gathering_complete: Arc<Notify>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionInsertError {
    InvalidNetworkId,
    CapacityReached,
    DuplicateNetworkId,
}

impl std::fmt::Display for SessionInsertError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidNetworkId => write!(f, "invalid NetherNet network ID"),
            Self::CapacityReached => write!(f, "maximum active peer sessions reached"),
            Self::DuplicateNetworkId => write!(f, "network ID already has an active session"),
        }
    }
}

impl std::error::Error for SessionInsertError {}

pub struct SessionRegistry {
    sessions: RwLock<HashMap<String, Arc<PeerSession>>>,
    max_sessions: usize,
}

impl Default for SessionRegistry {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_SESSIONS)
    }
}

impl SessionRegistry {
    pub fn new(max_sessions: usize) -> Self {
        Self {
            sessions: RwLock::new(HashMap::new()),
            max_sessions,
        }
    }

    pub async fn insert(
        &self,
        network_id: String,
        peer: Arc<dyn PeerConnection>,
        gathering_complete: Arc<Notify>,
    ) -> Result<Arc<PeerSession>, SessionInsertError> {
        if !valid_network_id(&network_id) {
            return Err(SessionInsertError::InvalidNetworkId);
        }

        let mut sessions = self.sessions.write().await;
        if sessions.contains_key(&network_id) {
            return Err(SessionInsertError::DuplicateNetworkId);
        }
        if sessions.len() >= self.max_sessions {
            return Err(SessionInsertError::CapacityReached);
        }

        let session = Arc::new(PeerSession {
            peer,
            gathering_complete,
        });
        sessions.insert(network_id, Arc::clone(&session));
        Ok(session)
    }

    pub async fn get(&self, network_id: &str) -> Option<Arc<PeerSession>> {
        self.sessions.read().await.get(network_id).cloned()
    }

    /// Remove a session and explicitly close its WebRTC peer connection.
    /// Returns false when the supplied network ID was not registered.
    pub async fn remove_and_close(&self, network_id: &str) -> bool {
        let session = self.sessions.write().await.remove(network_id);
        if let Some(session) = session {
            if let Err(error) = session.peer.close().await {
                eprintln!("NetherNet: error while closing peer session: {error}");
            }
            true
        } else {
            false
        }
    }

    pub async fn len(&self) -> usize {
        self.sessions.read().await.len()
    }

    pub async fn is_empty(&self) -> bool {
        self.sessions.read().await.is_empty()
    }
}

fn valid_network_id(network_id: &str) -> bool {
    !network_id.is_empty()
        && network_id.len() <= MAX_NETWORK_ID_BYTES
        && !network_id
            .bytes()
            .any(|byte| byte.is_ascii_control() || byte == b'/')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_ids_are_opaque_but_bounded_path_components() {
        assert!(valid_network_id("123456789012345"));
        assert!(valid_network_id("opaque-network-id"));
        assert!(valid_network_id("a".repeat(MAX_NETWORK_ID_BYTES).as_str()));
        assert!(!valid_network_id(""));
        assert!(!valid_network_id(
            "a".repeat(MAX_NETWORK_ID_BYTES + 1).as_str()
        ));
        assert!(!valid_network_id("bad/id"));
        assert!(!valid_network_id("bad\nid"));
    }
}
