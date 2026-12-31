# tokio-wireguard (vendored)

A copy of [tokio-wireguard](https://github.com/raftario/river) 0.1.3, licensed MIT OR Apache-2.0, with four small changes, each marked "Relay Inbox change" in the source:

1. Fall back to an IPv4 socket on computers where IPv6 is switched off.
2. Send timer packets (handshake retries and keepalives) to IPv4 servers in the address form the socket expects.
3. While a connection is being set up, wait briefly between checks instead of spinning, which could starve the task that moves packets (`src/tcp.rs`).
4. Handle incoming packets and socket reads and writes at once, instead of at the next scheduled round, which could be up to a second later and made every connection slow (`src/interface.rs`, `src/io.rs`).
