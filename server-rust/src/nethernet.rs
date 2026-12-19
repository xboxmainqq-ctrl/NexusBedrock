//! NetherNet data-channel message framing.
//!
//! The WebRTC data channels prepend one byte to every message. Reliable
//! messages may be fragmented; unreliable messages must be unfragmented.

const MAX_MESSAGE_SIZE: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameError {
    EmptyFrame,
    UnexpectedFragment { expected: u8, received: u8 },
    FragmentOnUnreliableChannel,
    MessageTooLarge,
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyFrame => write!(f, "NetherNet frame is missing its header byte"),
            Self::UnexpectedFragment { expected, received } => write!(
                f,
                "unexpected fragment header: expected {expected}, received {received}"
            ),
            Self::FragmentOnUnreliableChannel => {
                write!(f, "unreliable data channel cannot carry fragments")
            }
            Self::MessageTooLarge => write!(f, "reassembled NetherNet message is too large"),
        }
    }
}

impl std::error::Error for FrameError {}

/// Reassembles messages received on ReliableDataChannel.
///
/// Header values count down to zero: a frame with header 2 is followed by
/// headers 1 and 0. A header 0 without an active assembly is a whole message.
#[derive(Debug, Default)]
pub struct ReliableReassembler {
    expected_header: Option<u8>,
    buffer: Vec<u8>,
}

impl ReliableReassembler {
    /// Push one complete SCTP message. Returns Some(payload) when a full
    /// application message is ready, or None while waiting for more fragments.
    pub fn push(&mut self, frame: &[u8]) -> Result<Option<Vec<u8>>, FrameError> {
        let Some((&header, payload)) = frame.split_first() else {
            return Err(FrameError::EmptyFrame);
        };

        if let Some(expected) = self.expected_header {
            if header != expected {
                self.reset();
                return Err(FrameError::UnexpectedFragment {
                    expected,
                    received: header,
                });
            }

            if self.buffer.len().saturating_add(payload.len()) > MAX_MESSAGE_SIZE {
                self.reset();
                return Err(FrameError::MessageTooLarge);
            }

            self.buffer.extend_from_slice(payload);
            if header == 0 {
                return Ok(Some(std::mem::take(&mut self.buffer)));
            }

            self.expected_header = Some(header - 1);
            return Ok(None);
        }

        if header == 0 {
            if payload.len() > MAX_MESSAGE_SIZE {
                return Err(FrameError::MessageTooLarge);
            }
            return Ok(Some(payload.to_vec()));
        }

        if payload.len() > MAX_MESSAGE_SIZE {
            return Err(FrameError::MessageTooLarge);
        }

        self.buffer.clear();
        self.buffer.extend_from_slice(payload);
        self.expected_header = Some(header - 1);
        Ok(None)
    }

    pub fn reset(&mut self) {
        self.expected_header = None;
        self.buffer.clear();
    }

    pub fn is_assembling(&self) -> bool {
        self.expected_header.is_some()
    }
}

/// Remove the one-byte header from an unfragmented UnreliableDataChannel message.
pub fn decode_unreliable(frame: &[u8]) -> Result<Vec<u8>, FrameError> {
    let Some((&header, payload)) = frame.split_first() else {
        return Err(FrameError::EmptyFrame);
    };

    if header != 0 {
        return Err(FrameError::FragmentOnUnreliableChannel);
    }

    if payload.len() > MAX_MESSAGE_SIZE {
        return Err(FrameError::MessageTooLarge);
    }

    Ok(payload.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reliable_single_frame_returns_payload() {
        let mut reassembler = ReliableReassembler::default();
        assert_eq!(reassembler.push(&[0, 10, 20]), Ok(Some(vec![10, 20])));
        assert!(!reassembler.is_assembling());
    }

    #[test]
    fn reliable_fragments_are_reassembled_in_countdown_order() {
        let mut reassembler = ReliableReassembler::default();
        assert_eq!(reassembler.push(&[2, 1, 2]), Ok(None));
        assert_eq!(reassembler.push(&[1, 3, 4]), Ok(None));
        assert_eq!(
            reassembler.push(&[0, 5, 6]),
            Ok(Some(vec![1, 2, 3, 4, 5, 6]))
        );
    }

    #[test]
    fn reliable_rejects_out_of_order_fragments_and_resets() {
        let mut reassembler = ReliableReassembler::default();
        assert_eq!(reassembler.push(&[2, 1]), Ok(None));
        assert_eq!(
            reassembler.push(&[0, 2]),
            Err(FrameError::UnexpectedFragment {
                expected: 1,
                received: 0
            })
        );
        assert!(!reassembler.is_assembling());
    }

    #[test]
    fn unreliable_channel_rejects_fragment_headers() {
        assert_eq!(
            decode_unreliable(&[1, 10]),
            Err(FrameError::FragmentOnUnreliableChannel)
        );
    }

    #[test]
    fn both_decoders_reject_empty_frames() {
        let mut reassembler = ReliableReassembler::default();
        assert_eq!(reassembler.push(&[]), Err(FrameError::EmptyFrame));
        assert_eq!(decode_unreliable(&[]), Err(FrameError::EmptyFrame));
    }
}
