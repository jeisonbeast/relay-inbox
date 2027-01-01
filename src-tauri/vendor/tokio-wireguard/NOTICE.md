# tokio-wireguard (vendored)

A copy of [tokio-wireguard](https://github.com/raftario/river) 0.1.3, licensed MIT OR Apache-2.0, with the changes below. Each is marked "Relay Inbox change" in the source.

Getting it to run everywhere:

1. Fall back to an IPv4 socket on computers where IPv6 is switched off (`src/interface/tunnel.rs`).
2. Send timer packets (handshake retries and keepalives) to IPv4 servers in the address form the socket expects (`src/interface/tunnel.rs`).

Correctness:

3. Registering a socket overwrote a slot whose socket was still in use, so opening a connection silently cut off an earlier one; slots of finished sockets were never reused. A slot is now reused only when it is free (`src/interface/sockets.rs`).
4. Picking a local port gave up at once when the first port tried was taken. It now tries the following ports, and ports are handed out in order from a random start instead of at random, so a port used a moment ago is not picked again while the other side may still remember it (`src/interface/allocations.rs`).
5. A connection that is dropped is ended and the packet loop told at once, instead of at the loop's next scheduled round (`src/io.rs`, `src/tcp.rs`).

Speed:

6. Waiting for a connection to be set up is done by being woken when the server answers, instead of checking in a loop (`src/tcp.rs`).
7. Incoming packets and socket reads and writes are handled at once instead of at the next scheduled round, and "run a round now" is a flag rather than a timer set to the present, which waited for the runtime's next millisecond tick on every packet (`src/interface.rs`, `src/io.rs`).
8. Everything that has arrived is taken in one go, and everything a round produced is sent in one go, instead of one packet per turn of the loop (`src/interface.rs`).
9. The UDP socket asks for larger buffers so a burst of packets is not dropped while the loop is busy (`src/interface/tunnel.rs`).
10. Connections do not hold small pieces back (Nagle) or delay acknowledgements: they relay someone else's stream (`src/tcp.rs`).
