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

The diagnostic HTTP service in `src/status.rs` is separate from the
NetherNet signaling listener in `src/signaling.rs`. The signaling listener
starts only when all required authentication and operator-identity environment
variables are configured. Partial configuration is a startup error.

The signaling listener now implements bounded `GET /v1/join` metadata and
`POST /v1/join/{networkId}` SDP exchange. It loads trusted JWKS and the
persistent operator key from explicit local paths, verifies client identity,
creates a max-bundle WebRTC peer, returns a complete ICE-gathered answer with
a signed server identity, and retains the peer in a bounded session registry.
Failed and closed peer connections request session cleanup. HTTP requests,
SDP bodies, concurrent connections, and active sessions are bounded.

The first Bedrock `LoginPacket` now has a bounded envelope decoder in
`src/login.rs`. It reads the big-endian client protocol integer and the
length-prefixed opaque connection-request bytes, with a 128 KiB cap and strict
truncation/trailing-byte checks. The inner connection-request token structure
is intentionally kept opaque at this stage: its identity chain, multiplayer
token, client-data JWT, and client public key still require cryptographic
validation before the server may trust a player identity.

This is still only the transport/signaling layer. It does not yet implement
the Bedrock Login handshake, packet dispatch, encryption/session state,
resource-pack flow, world data, or gameplay. A successful signaling response
must not be interpreted as proof that a Bedrock client can join and play.

Remaining gates before claiming client compatibility:

- Add captured, non-secret signaling fixtures and end-to-end interoperability
  tests against an actual Bedrock client.
- Configure and validate reachable ICE candidates. The current implementation
  binds ephemeral host UDP candidates only; clients outside the host network
  may fail behind NAT. STUN/TURN support is not configured yet.
- Implement the Bedrock Login handshake, negotiated network settings, packet
  dispatch, and subsequent gameplay protocol.
- Verify that the deployment exposes HTTPS signaling and the required UDP
  connectivity; do not expose the plaintext listener directly to the internet.

## SDP inspection module

The new `src/sdp.rs` module performs bounded, non-cryptographic inspection
of an incoming SDP document. It enforces a 256 KiB input limit, extracts
fingerprint attributes and a single identity attribute, and produces an SDP
copy with the identity line removed before it is handed to WebRTC.

This is deliberately only a parsing boundary. The module decodes the bounded
identity envelope and parses the detached JWS protected header. The
`auth.rs` module verifies RS256 GameServerToken signatures against caller-
supplied trusted JWKS, checks issuer/audience/time claims, extracts the
validated P-384 `cpk`, and verifies the detached ES384 fingerprint signature.
The `server_identity.rs` module loads a persistent PKCS#8 P-384 operator key
and creates the self-signed JWT plus detached fingerprint assertion used in
server answers. The WebRTC helper composes these checks into an authenticated
SDP answer, but no HTTP route calls it yet.


Legacy Login authentication now has a separate verifier in `src/login_auth.rs`.
It verifies ES384 signatures, bounded JWT segments, expiry/not-before claims,
the one-token self-signed offline chain, and the three-token Mojang chain
against a pinned public key. It also verifies the separately signed ClientData
JWT with the final chain key. Guest authentication is rejected. This does not
yet complete the modern multiplayer-token path: non-empty `Token` values are
parsed but are not accepted as authenticated until their trusted issuer,
audience, signing key, and player claims are verified. No player session or
successful Bedrock Login response is created yet.
