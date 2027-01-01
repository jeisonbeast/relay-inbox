//! A WireGuard tunnel that lives inside the app.
//!
//! Nothing here touches the computer's network settings, needs administrator rights or
//! installs a driver. The tunnel is a few sockets inside this process, and the only way in
//! is a SOCKS5 door on 127.0.0.1 that the rest of the app uses for pictures in mail and for
//! the private link window. Everything else on the computer is untouched.

use crate::error::{Error, Result};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_wireguard::config::{Address, Config, Interface as InterfaceConfig, Peer};
use tokio_wireguard::interface::Interface;
use tokio_wireguard::x25519::{PublicKey, StaticSecret};

/// Where the config is kept in the system keychain. It holds a private key, so it never
/// goes into the settings file.
pub const KEYCHAIN_ID: &str = "vpn-wireguard";

#[derive(Debug, Clone)]
pub struct WgConfig {
    private_key: [u8; 32],
    public_key: [u8; 32],
    address: Address,
    pub endpoint: SocketAddr,
    /// As written in the file, for showing to the person.
    pub endpoint_text: String,
    dns: Vec<IpAddr>,
    keepalive: Option<u16>,
}

fn key(value: &str, what: &str) -> Result<[u8; 32]> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(value.trim())
        .map_err(|_| Error::msg(format!("The {what} in the WireGuard config is not valid.")))?;
    bytes.try_into().map_err(|_| Error::msg(format!("The {what} in the WireGuard config is not valid.")))
}

/// Read a standard WireGuard configuration file.
pub fn parse(text: &str) -> Result<WgConfig> {
    let mut section = String::new();
    let mut values: HashMap<(String, String), String> = HashMap::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.trim().to_lowercase();
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            // Keys end in "=" themselves, so only the first one separates name from value.
            values.entry((section.clone(), k.trim().to_lowercase())).or_insert_with(|| v.trim().to_string());
        }
    }
    let get = |section: &str, name: &str| values.get(&(section.to_string(), name.to_string())).map(String::as_str);
    let missing = |what: &str| Error::msg(format!("This does not look like a complete WireGuard config: {what} is missing."));

    let private_key = key(get("interface", "privatekey").ok_or_else(|| missing("PrivateKey"))?, "PrivateKey")?;
    let public_key = key(get("peer", "publickey").ok_or_else(|| missing("PublicKey"))?, "PublicKey")?;
    if get("peer", "presharedkey").is_some_and(|v| !v.is_empty()) {
        return Err(Error::msg("This config uses a preshared key, which the built-in tunnel does not support yet."));
    }
    let address: Address = get("interface", "address")
        .ok_or_else(|| missing("Address"))?
        .parse()
        .map_err(|_| Error::msg("The Address line in the WireGuard config is not valid."))?;
    let endpoint_text = get("peer", "endpoint").ok_or_else(|| missing("Endpoint"))?.to_string();
    // The server may be given by name. Looking it up is the one thing that has to happen
    // outside the tunnel, because the tunnel does not exist yet.
    let endpoint = std::net::ToSocketAddrs::to_socket_addrs(endpoint_text.as_str())
        .ok()
        .and_then(|mut found| found.next())
        .ok_or_else(|| Error::msg(format!("The VPN server {endpoint_text} could not be found.")))?;
    let dns = get("interface", "dns").unwrap_or("").split(',').filter_map(|d| d.trim().parse().ok()).collect();
    let keepalive = get("peer", "persistentkeepalive").and_then(|v| v.parse().ok()).filter(|v| *v > 0);
    Ok(WgConfig { private_key, public_key, address, endpoint, endpoint_text, dns, keepalive })
}

pub struct Tunnel {
    /// The SOCKS5 door on 127.0.0.1.
    pub port: u16,
    pub server: String,
    interface: Interface,
    door: tokio::task::JoinHandle<()>,
}

impl Tunnel {
    pub fn stop(self) {
        self.door.abort();
        self.interface.close();
    }
}

struct Shared {
    interface: Interface,
    dns: Vec<IpAddr>,
    names: parking_lot::Mutex<HashMap<String, (IpAddr, Instant)>>,
}

/// Bring the tunnel up and open the door. Fails if the server does not answer, so a wrong
/// key or a dead server shows up now and not as pictures that silently never load.
pub async fn start(config: WgConfig) -> Result<Tunnel> {
    let has_v4 = config.address.v4().is_some();
    // Everything the app sends through the door goes to the VPN server.
    let mut routes: Vec<ipnet::IpNet> = Vec::new();
    if has_v4 {
        routes.push("0.0.0.0/0".parse().unwrap());
    }
    if config.address.v6().is_some() {
        routes.push("::/0".parse().unwrap());
    }
    let wg = Config {
        interface: InterfaceConfig {
            private_key: StaticSecret::from(config.private_key),
            address: config.address,
            listen_port: None,
            // Small enough to fit inside any ordinary connection, tunnels over mobile data included.
            mtu: Some(1280),
        },
        peers: vec![Peer {
            public_key: PublicKey::from(config.public_key),
            endpoint: Some(config.endpoint),
            allowed_ips: routes,
            persistent_keepalive: Some(config.keepalive.unwrap_or(25)),
        }],
    };
    // The default pace (ten rounds a second) makes every page and picture feel slow; this
    // keeps the tunnel responsive for the short bursts a mail app produces.
    let mut options = tokio_wireguard::interface::Options::default();
    options.poll_interval = Duration::from_millis(10);
    // The default receive window (64 KB) caps a download at well under a megabyte a second
    // over an ordinary internet path. A larger one lets pages and pictures come in quickly.
    options.tcp.recv_buffer_size = 512 * 1024;
    options.tcp.send_buffer_size = 64 * 1024;
    let interface = Interface::new_with(wg, options).map_err(|e| Error::msg(format!("The tunnel could not be started: {e}")))?;
    let mut dns = config.dns.clone();
    if !has_v4 {
        dns.retain(IpAddr::is_ipv6);
    }
    if dns.is_empty() {
        // Asked through the tunnel, so the lookup comes from the VPN server, not from here.
        dns.push(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)));
    }
    let shared = Arc::new(Shared { interface: interface.clone(), dns, names: Default::default() });

    // Prove the tunnel carries traffic before anyone relies on it. Any reply will do, even
    // "no such name": it can only have come back through the tunnel.
    if ask(&shared, "one.one.one.one").await.is_none() {
        interface.close();
        return Err(Error::msg(format!(
            "The VPN server {} did not answer. Check that the config is current: providers expire old keys, and a config can only be used from one place at a time.",
            config.endpoint_text
        )));
    }

    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let port = listener.local_addr()?.port();
    let door = tokio::spawn(async move {
        loop {
            let Ok((client, _)) = listener.accept().await else { break };
            let shared = shared.clone();
            tokio::spawn(async move {
                let _ = serve(client, shared).await;
            });
        }
    });
    Ok(Tunnel { port, server: config.endpoint_text, interface, door })
}

/// One SOCKS5 conversation: no sign-in, CONNECT only, which is all the app's own clients use.
async fn serve(mut client: tokio::net::TcpStream, shared: Arc<Shared>) -> std::io::Result<()> {
    // Pass every piece on at once. Left on, the system holds a small piece back until the
    // previous one is acknowledged, which the other side delays by up to 40 ms: that wait was
    // added to every step of every secure handshake.
    let _ = client.set_nodelay(true);
    let refuse = |code: u8| [5u8, code, 0, 1, 0, 0, 0, 0, 0, 0];
    let mut head = [0u8; 2];
    client.read_exact(&mut head).await?;
    if head[0] != 5 {
        return Ok(());
    }
    let mut methods = vec![0u8; head[1] as usize];
    client.read_exact(&mut methods).await?;
    client.write_all(&[5, 0]).await?;

    let mut request = [0u8; 4];
    client.read_exact(&mut request).await?;
    if request[1] != 1 {
        client.write_all(&refuse(7)).await?;
        return Ok(());
    }
    let ip = match request[3] {
        1 => {
            let mut raw = [0u8; 4];
            client.read_exact(&mut raw).await?;
            Some(IpAddr::from(raw))
        }
        4 => {
            let mut raw = [0u8; 16];
            client.read_exact(&mut raw).await?;
            Some(IpAddr::from(raw))
        }
        3 => {
            let mut len = [0u8; 1];
            client.read_exact(&mut len).await?;
            let mut name = vec![0u8; len[0] as usize];
            client.read_exact(&mut name).await?;
            let name = String::from_utf8_lossy(&name).into_owned();
            match name.parse::<IpAddr>() {
                Ok(ip) => Some(ip),
                Err(_) => resolve(&shared, &name).await.ok(),
            }
        }
        _ => None,
    };
    let mut port = [0u8; 2];
    client.read_exact(&mut port).await?;
    let port = u16::from_be_bytes(port);
    let Some(ip) = ip else {
        client.write_all(&refuse(4)).await?;
        return Ok(());
    };

    let connect = tokio_wireguard::TcpStream::connect(SocketAddr::new(ip, port), &shared.interface);
    let mut remote = match tokio::time::timeout(Duration::from_secs(20), connect).await {
        Ok(Ok(stream)) => stream,
        other => {
            if cfg!(test) {
                eprintln!("tunnel connect to {ip}:{port} failed: {:?}", other.map(|r| r.map(|_| ())));
            }
            client.write_all(&refuse(5)).await?;
            return Ok(());
        }
    };
    client.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
    let _ = tokio::io::copy_bidirectional_with_sizes(&mut client, &mut remote, 64 * 1024, 64 * 1024).await;
    Ok(())
}

/// Look a name up through the tunnel, so the question is asked from the VPN server's side.
async fn resolve(shared: &Shared, name: &str) -> Result<IpAddr> {
    let wanted = name.trim_end_matches('.').to_lowercase();
    if let Some((ip, until)) = shared.names.lock().get(&wanted).copied() {
        if until > Instant::now() {
            return Ok(ip);
        }
    }
    let failed = || Error::msg(format!("{wanted} could not be looked up through the VPN."));
    let (query, reply) = ask(shared, &wanted).await.ok_or_else(failed)?;
    let ip = dns_answer(&reply, &query[..2]).ok_or_else(failed)?;
    shared.names.lock().insert(wanted, (ip, Instant::now() + Duration::from_secs(600)));
    Ok(ip)
}

/// Send one question to the tunnel's DNS servers and return (question, reply).
async fn ask(shared: &Shared, name: &str) -> Option<(Vec<u8>, Vec<u8>)> {
    let query = dns_query(name)?;
    for server in &shared.dns {
        for _attempt in 0..2 {
            let local: SocketAddr = if server.is_ipv4() { "0.0.0.0:0".parse().unwrap() } else { "[::]:0".parse().unwrap() };
            let Ok(socket) = tokio_wireguard::UdpSocket::bind(local, &shared.interface).await else { continue };
            if socket.send_to(&query, SocketAddr::new(*server, 53)).await.is_err() {
                continue;
            }
            let mut reply = Vec::with_capacity(1500);
            if let Ok(Ok(_)) = tokio::time::timeout(Duration::from_secs(4), socket.recv_from(&mut reply)).await {
                if reply.len() >= 12 && reply[..2] == query[..2] {
                    return Some((query, reply));
                }
            }
        }
    }
    None
}

/// A plain question for the IPv4 address of a name.
fn dns_query(name: &str) -> Option<Vec<u8>> {
    let id = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.subsec_nanos() & 0xffff) as u16;
    let mut out = Vec::with_capacity(32 + name.len());
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(&[0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]);
    for label in name.split('.') {
        if label.is_empty() || label.len() > 63 || !label.is_ascii() {
            return None;
        }
        out.push(label.len() as u8);
        out.extend_from_slice(label.as_bytes());
    }
    out.extend_from_slice(&[0, 0, 1, 0, 1]);
    Some(out)
}

/// The first address in a reply, skipping over aliases.
fn dns_answer(reply: &[u8], id: &[u8]) -> Option<IpAddr> {
    if reply.len() < 12 || &reply[..2] != id || reply[3] & 0x0f != 0 {
        return None;
    }
    let questions = u16::from_be_bytes([reply[4], reply[5]]) as usize;
    let answers = u16::from_be_bytes([reply[6], reply[7]]) as usize;
    let mut at = 12;
    let skip_name = |mut at: usize| -> Option<usize> {
        loop {
            let len = *reply.get(at)? as usize;
            if len & 0xc0 == 0xc0 {
                return Some(at + 2);
            }
            if len == 0 {
                return Some(at + 1);
            }
            at += 1 + len;
        }
    };
    for _ in 0..questions {
        at = skip_name(at)? + 4;
    }
    for _ in 0..answers {
        at = skip_name(at)?;
        let kind = u16::from_be_bytes([*reply.get(at)?, *reply.get(at + 1)?]);
        let len = u16::from_be_bytes([*reply.get(at + 8)?, *reply.get(at + 9)?]) as usize;
        let data = reply.get(at + 10..at + 10 + len)?;
        if kind == 1 && len == 4 {
            return Some(IpAddr::from([data[0], data[1], data[2], data[3]]));
        }
        at += 10 + len;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "[Interface]\n# Bouncing = 3\nPrivateKey = oK56DE9Ue9zK76rAc8pBl6opph+1v36lm7cXXsQKrQM=\nAddress = 10.2.0.2/32\nDNS = 10.2.0.1\n\n[Peer]\n# US-FREE#1\nPublicKey = xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=\nAllowedIPs = 0.0.0.0/0\nEndpoint = 127.0.0.1:51820\n";

    #[test]
    fn reads_a_provider_config() {
        let c = parse(SAMPLE).unwrap();
        assert_eq!(c.endpoint, "127.0.0.1:51820".parse().unwrap());
        assert_eq!(c.dns, vec!["10.2.0.1".parse::<IpAddr>().unwrap()]);
        assert!(c.address.v4().is_some());
        assert_eq!(c.keepalive, None);
    }

    #[test]
    fn explains_what_is_wrong_with_a_bad_config() {
        let text = |r: Result<WgConfig>| r.unwrap_err().to_string();
        assert!(text(parse("hello")).contains("PrivateKey is missing"));
        assert!(text(parse(&SAMPLE.replace("PrivateKey = oK56", "PrivateKey = !!"))).contains("PrivateKey"));
        assert!(text(parse(&SAMPLE.replace("Endpoint = 127.0.0.1:51820\n", ""))).contains("Endpoint is missing"));
        assert!(text(parse(&format!("{SAMPLE}PresharedKey = abc\n"))).contains("preshared key"));
    }

    /// Needs the test exit server: set RELAYINBOX_TEST_WG to the wgslirpy binary and run a
    /// plain web server on 127.0.0.1:8899.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn live_tunnel_carries_web_requests_and_name_lookups() {
        use base64::Engine;
        let Ok(exit) = std::env::var("RELAYINBOX_TEST_WG") else { return eprintln!("RELAYINBOX_TEST_WG not set, skipping") };
        let b64 = base64::engine::general_purpose::STANDARD;
        let (client_private, client_public) = tokio_wireguard::x25519::keypair();
        let (server_private, server_public) = tokio_wireguard::x25519::keypair();
        struct Guard(std::process::Child);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let mut server = Guard(std::process::Command::new(exit)
            .args(["-k", &b64.encode(server_private.to_bytes()), "-K", &b64.encode(client_public.as_bytes()), "-b", "127.0.0.1:51998", "-D", "10.0.2.3:53"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap());
        tokio::time::sleep(Duration::from_millis(500)).await;
        // RELAYINBOX_TEST_WG_VIA names a port where a relay adds delay before the exit server,
        // to measure the tunnel over something like a real internet path.
        let port = std::env::var("RELAYINBOX_TEST_WG_VIA").unwrap_or_else(|_| "51998".into());
        let text = format!(
            "[Interface]\nPrivateKey = {}\nAddress = 10.0.2.15/32\nDNS = 10.0.2.3\n\n[Peer]\nPublicKey = {}\nAllowedIPs = 0.0.0.0/0\nEndpoint = 127.0.0.1:{port}\n",
            b64.encode(client_private.to_bytes()),
            b64.encode(server_public.as_bytes())
        );
        let tunnel = start(parse(&text).unwrap()).await.expect("tunnel comes up");
        let proxy = format!("socks5h://127.0.0.1:{}", tunnel.port);

        // By address and by name: the name is looked up on the far side of the tunnel.
        for url in ["http://127.0.0.1:8899/by-address", "http://localhost:8899/by-name"] {
            let proxy = proxy.clone();
            let began = Instant::now();
            let body = tokio::task::spawn_blocking(move || {
                reqwest::blocking::Client::builder().proxy(reqwest::Proxy::all(&proxy).unwrap()).timeout(Duration::from_secs(20)).build().unwrap().get(url).send().unwrap().text().unwrap()
            })
            .await
            .unwrap();
            assert!(body.contains("Served by the test proxy"), "{url}: {body}");
            eprintln!("timing: {url} through the tunnel took {:?}", began.elapsed());
        }

        // A larger download, when a file server is offered: speed matters for pictures.
        if let Ok(big) = std::env::var("RELAYINBOX_TEST_BIG") {
            let proxy = proxy.clone();
            let began = Instant::now();
            let size = tokio::task::spawn_blocking(move || {
                reqwest::blocking::Client::builder().proxy(reqwest::Proxy::all(&proxy).unwrap()).timeout(Duration::from_secs(60)).build().unwrap().get(big).send().unwrap().bytes().unwrap().len()
            })
            .await
            .unwrap();
            let secs = began.elapsed().as_secs_f64();
            eprintln!("timing: {size} bytes through the tunnel in {secs:.2}s ({:.1} MB/s)", size as f64 / 1_000_000.0 / secs);
            assert!(size > 1_000_000 && secs < 30.0);
        }

        // With the tunnel stopped the door is shut: nothing falls back to a direct connection.
        let port = tunnel.port;
        tunnel.stop();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_err(), "the door closes with the tunnel");

        // A server that never answers is reported, not waited on for ever.
        let _ = server.0.kill();
        let _ = server.0.wait();
        let began = Instant::now();
        let dead = start(parse(&text).unwrap()).await;
        assert!(dead.is_err() && began.elapsed() < Duration::from_secs(30), "took {:?}", began.elapsed());
        assert!(dead.err().unwrap().to_string().contains("did not answer"));
    }

    /// Speed through a tunnel to a WireGuard server that is already running. The config file
    /// and the addresses to fetch come from the environment.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore]
    async fn bench_tunnel_speed() {
        let Ok(conf) = std::env::var("RELAYINBOX_BENCH_CONF") else { return eprintln!("RELAYINBOX_BENCH_CONF not set, skipping") };
        let base = std::env::var("RELAYINBOX_BENCH_BASE").expect("RELAYINBOX_BENCH_BASE");
        let began = Instant::now();
        let tunnel = start(parse(&std::fs::read_to_string(conf).unwrap()).unwrap()).await.expect("tunnel comes up");
        eprintln!("bench: connected in {:?}", began.elapsed());
        let proxy = format!("socks5h://127.0.0.1:{}", tunnel.port);
        let client = crate::mail::remote_images::client(&proxy).unwrap();
        let shared = client.clone();
        let get = move |path: &'static str| {
            let client = shared.clone();
            let url = format!("{base}/{}", path.trim_start_matches('!'));
            // A leading "!" asks for a connection of its own instead of a reused one.
            let fresh = path.starts_with('!');
            tokio::task::spawn_blocking(move || {
                let began = Instant::now();
                let mut request = client.get(url);
                if fresh {
                    request = request.header("Connection", "close");
                }
                let n = match request.send().and_then(|r| r.bytes()) {
                    Ok(b) => b.len(),
                    Err(e) => {
                        eprintln!("bench: request failed after {:?}: {e:?}", began.elapsed());
                        0
                    }
                };
                (n, began.elapsed())
            })
        };
        let (n, took) = get("small").await.unwrap();
        eprintln!("bench: first small request ({n} bytes) {took:?}");
        let (n, took) = get("small").await.unwrap();
        eprintln!("bench: second small request ({n} bytes) {took:?}");
        let (n, took) = get("big").await.unwrap();
        eprintln!("bench: one large file, {n} bytes in {took:?} = {:.2} MB/s", n as f64 / 1e6 / took.as_secs_f64());
        let began = Instant::now();
        let all = futures_join(vec![get("pic"), get("pic"), get("pic"), get("pic"), get("pic"), get("pic"), get("pic"), get("pic"), get("pic"), get("pic"), get("pic"), get("pic")]).await;
        let total: usize = all.iter().map(|(n, _)| n).sum();
        let slowest = all.iter().map(|(_, t)| *t).max().unwrap();
        eprintln!("bench: 12 pictures at once, {total} bytes, all in {:?} (slowest {slowest:?}) = {:.2} MB/s", began.elapsed(), total as f64 / 1e6 / began.elapsed().as_secs_f64());
        // Many rounds of connections opened together: none may be turned away.
        let began = Instant::now();
        let mut lost = 0;
        for _ in 0..25 {
            let all = futures_join((0..12).map(|_| get("!small")).collect()).await;
            lost += all.iter().filter(|(n, _)| *n == 0).count();
        }
        eprintln!("bench: 300 new connections in rounds of 12: {lost} failed, {:?}", began.elapsed());
        assert_eq!(lost, 0);
        drop(get);
        // Hang up properly, so the test server is not left holding half-open connections
        // that would trip up the next run.
        drop(client);
        tokio::time::sleep(Duration::from_millis(500)).await;
        tunnel.stop();
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    /// Against a real VPN server: connect, then time real web addresses one by one and together.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore]
    async fn real_vpn_timings() {
        let Ok(conf) = std::env::var("RELAYINBOX_REAL_CONF") else {
            return eprintln!("RELAYINBOX_REAL_CONF not set, skipping");
        };
        let urls: Vec<String> = std::env::var("RELAYINBOX_REAL_URLS")
            .unwrap_or_default()
            .split_whitespace()
            .map(String::from)
            .collect();
        let began = Instant::now();
        let tunnel = match start(parse(&std::fs::read_to_string(conf).unwrap()).unwrap()).await {
            Ok(t) => t,
            Err(e) => return eprintln!("real: could not connect: {e}"),
        };
        eprintln!("real: connected in {:?}", began.elapsed());
        let proxy = format!("socks5h://127.0.0.1:{}", tunnel.port);
        let client = crate::mail::remote_images::client(&proxy).unwrap();
        let get = move |url: String| {
            let client = client.clone();
            tokio::task::spawn_blocking(move || {
                let began = Instant::now();
                let out = match client.get(&url).send().and_then(|r| {
                    let v = format!("{:?}", r.version());
                    r.bytes().map(|b| (b, v))
                }) {
                    Ok((b, v)) => format!("{} bytes {v}", b.len()),
                    Err(e) => format!("FAILED {e}"),
                };
                (url, out, began.elapsed())
            })
        };
        for round in ["cold", "warm"] {
            for url in &urls {
                let (url, out, took) = get(url.clone()).await.unwrap();
                eprintln!("real: {round} {took:>10.1?}  {out}  {url}");
            }
        }
        let began = Instant::now();
        let all = futures_join(
            urls.iter()
                .map(|u| {
                    get(format!(
                        "{u}{}x={}",
                        if u.contains('?') { "&" } else { "?" },
                        began.elapsed().as_nanos()
                    ))
                })
                .collect(),
        )
        .await;
        for (url, out, took) in &all {
            eprintln!(
                "real: together {took:>10.1?}  {out}  {}",
                &url[..url.len().min(70)]
            );
        }
        eprintln!(
            "real: {} together, all done in {:?}",
            all.len(),
            began.elapsed()
        );
        tunnel.stop();
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    async fn futures_join<T: Send + 'static>(tasks: Vec<tokio::task::JoinHandle<T>>) -> Vec<T> {
        let mut out = Vec::new();
        for t in tasks {
            out.push(t.await.unwrap());
        }
        out
    }

    #[test]
    fn dns_packets_round_trip() {
        let q = dns_query("example.com").unwrap();
        assert_eq!(&q[12..], b"\x07example\x03com\x00\x00\x01\x00\x01");
        // A reply with an alias first, then the address.
        let mut reply = q.clone();
        reply[2] = 0x81;
        reply[3] = 0x80;
        reply[7] = 2;
        reply.extend_from_slice(&[0xc0, 0x0c, 0, 5, 0, 1, 0, 0, 0, 60, 0, 2, 0xc0, 0x0c]);
        reply.extend_from_slice(&[0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 93, 184, 216, 34]);
        assert_eq!(dns_answer(&reply, &q[..2]), Some("93.184.216.34".parse().unwrap()));
        assert_eq!(dns_answer(&reply, &[0, 0]), None, "an answer to someone else's question is ignored");
        assert_eq!(dns_answer(&reply[..20], &q[..2]), None, "a cut-off reply does not crash");
        assert!(dns_query("bad..name").is_none());
    }
}
