# NetherNet implementation notes

This document records the transport requirements that must be met before
NexoraRust advertises itself as a compatible Bedrock server.

## Version target

The official Bedrock protocol reference lists Minecraft 1.26.60 as protocol
2225. Keep this value tied to the selected protocol release and update it only
after checking the version-specific reference.

Reference:
- https://mojang.github.io/bedrock-protocol-docs/1.26.60/

## Connection architecture

NetherNet uses WebRTC data channels for game traffic. HTTP signaling is used
only to exchange the WebRTC offer and answer; after negotiation, game traffic
flows directly over the WebRTC connection.

The official onboarding guide defines this flow:

1. Client sends `GET /v1/join` to check support and obtain server metadata.
2. Metadata includes `name`, `protocol`, `version`, `level`, `players`,
   `maxPlayers`, and `gameType`.
3. Client sends `POST /v1/join/{networkId}` with an SDP offer as
   `application/sdp`.
4. Server returns a complete SDP answer as `application/sdp`.
5. WebRTC establishes the peer connection and opens the data channel.

Reference:
- https://mojang.github.io/bedrock-protocol-docs/guides/nether-net-onboarding-guide/

## Security requirements

A working implementation must not treat signaling as an unauthenticated
string exchange.

- Validate the client's `a=identity` assertion and GameServerToken.
- Verify the signed SDP fingerprint data against the client's public key.
- Apply admission policy only after the identity is validated.
- Add a server-side `a=identity` assertion to every SDP answer.
- Keep the operator keypair persistent; changing it changes the client's
  trust identity.
- Prefer HTTPS signaling in production.

The official guide describes the assertion envelope, JWT checks, detached JWS
fingerprint signature, and trust-on-first-use behavior in detail. Do not
replace these checks with a permissive placeholder.


## Data-channel framing

The official guide specifies two SCTP data channels:

- ReliableDataChannel: ordered and reliable; supports fragmentation.
- UnreliableDataChannel: unordered and unreliable; must not be fragmented.

Every SCTP message begins with a one-byte framing header. A zero header means
a complete message, or the final fragment of a fragmented reliable message.
A positive header is a countdown of the number of fragments still to follow.
For example, a three-part message arrives with headers 2, 1, then 0.

NexoraRust now implements the byte-header decoder and bounded reliable
fragment reassembly in `src/nethernet.rs`. This module only processes message
framing; it does not create WebRTC peers or open SCTP channels.

## NexoraRust implementation gates

The diagnostic HTTP service in `src/status.rs` is intentionally separate
from NetherNet. It does not expose `/v1/join`, because a successful response
to that endpoint tells the Bedrock client that NetherNet is supported.

Before adding that route, NexoraRust must have all of the following:

- A WebRTC implementation with the data-channel configuration required by
  the client.
- Complete ICE gathering before returning the SDP answer (the documented
  signaling flow uses non-trickle ICE).
- Correct client identity validation and server identity signing.
- Bounded request bodies, connection limits, timeouts, and safe error paths.
- Tests using captured protocol fixtures that contain no real player secrets.

Only after these gates pass should `GET /v1/join` return a success status.

## SDP inspection module

The new `src/sdp.rs` module performs bounded, non-cryptographic inspection
of an incoming SDP document. It enforces a 256 KiB input limit, extracts
fingerprint attributes and a single identity attribute, and produces an SDP
copy with the identity line removed before it is handed to WebRTC.

This is deliberately only a parsing boundary. The module now decodes the
bounded identity envelope and structurally parses the detached JWS protected
header (currently accepting ES384 and its 96-byte compact signature form).
It still does **not** verify the GameServerToken JWT against Minecraft auth
service public keys, verify the detached JWS cryptographically against the
validated `cpk`, or authorize a player. Signaling must remain
disabled until those cryptographic checks and server-side identity signing
are implemented.

The SDP module also builds the canonical fingerprint JSON payload used as the
detached JWS signing input. This is serialization only: signature verification
still requires validating the GameServerToken, extracting its `cpk` key, and
verifying the detached JWS with an explicitly supported algorithm.
