use std::{
    any::type_name,
    fmt, iter,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    ops::Range,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc,
    },
};

use rand::Rng;

#[derive(Clone)]
pub struct Allocations {
    pub address: crate::config::Address,
    list: Arc<[Port]>,
    /// Relay Inbox change: where the next automatic port is taken from. See `acquire`.
    next: Arc<AtomicU32>,
}

#[derive(Clone, Copy)]
pub struct Allocation {
    address: SocketAddr,
    proto: Proto,
}

#[derive(Clone, Copy)]
pub enum Proto {
    Tcp,
    Udp,
}

impl Allocations {
    const EPHEMERAL_RANGE: Range<u16> = Range {
        start: 49152,
        end: 65535,
    };

    pub fn new(config: &crate::config::Interface) -> Self {
        Self {
            address: config.address,
            list: iter::repeat_with(Port::new)
                .take(u16::MAX as usize)
                .collect(),
            next: Arc::new(AtomicU32::new(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.subsec_nanos() >> 8)
                    .unwrap_or(0),
            )),
        }
    }

    // TODO: Rework this to allow any src+dst+port for TCP
    pub fn acquire(
        &self,
        address: impl Into<SocketAddr>,
        proto: Proto,
        rng: &mut impl Rng,
    ) -> Option<Allocation> {
        let address = address.into();
        let ip = address.ip();

        match address.port() {
            0 => {
                // Relay Inbox change: hand ports out in order, starting somewhere random,
                // instead of picking each one at random. A random pick soon lands on a port
                // that a just-closed connection to the same server used, which that server
                // may still remember; the new connection then waits for a resend.
                let span = (Self::EPHEMERAL_RANGE.end - Self::EPHEMERAL_RANGE.start) as u32;
                let start = Self::EPHEMERAL_RANGE.start + (self.next.fetch_add(1, Ordering::Relaxed) % span) as u16;
                let mut port = start;
                // Relay Inbox change: the original gave up at once when the first port it
                // tried was taken (its "back at the start" test was true on the first try),
                // so a connection now and then failed for no reason. Try the next ports.
                loop {
                    if let Some(found) = self.acquire((ip, port), proto, rng) {
                        break Some(found);
                    }
                    port = if port + 1 >= Self::EPHEMERAL_RANGE.end {
                        Self::EPHEMERAL_RANGE.start
                    } else {
                        port + 1
                    };
                    if port == start {
                        break None;
                    }
                }
            }

            port => {
                let slot = self.list.get(port as usize)?;

                let ip = match ip {
                    IpAddr::V4(ip) => {
                        let interface = self.address.v4()?;
                        match ip {
                            Ipv4Addr::UNSPECIFIED => IpAddr::V4(interface),
                            _ if ip == interface => IpAddr::V4(interface),
                            _ => return None,
                        }
                    }
                    IpAddr::V6(ip) => {
                        let interface = self.address.v6()?;
                        match ip {
                            Ipv6Addr::UNSPECIFIED => IpAddr::V6(interface),
                            _ if ip == interface => IpAddr::V6(interface),
                            _ => return None,
                        }
                    }
                };

                match (slot, ip, proto) {
                    (Port { tcp_v4: slot, .. }, IpAddr::V4(..), Proto::Tcp)
                    | (Port { tcp_v6: slot, .. }, IpAddr::V6(..), Proto::Tcp)
                    | (Port { udp_v4: slot, .. }, IpAddr::V4(..), Proto::Udp)
                    | (Port { udp_v6: slot, .. }, IpAddr::V6(..), Proto::Udp)
                        if slot
                            .compare_exchange(false, true, Ordering::Relaxed, Ordering::Relaxed)
                            .is_ok() =>
                    {
                        Some(Allocation {
                            address: SocketAddr::new(ip, port),
                            proto,
                        })
                    }
                    _ => None,
                }
            }
        }
    }

    pub fn release(&self, allocation: Allocation) {
        if let Some(slot) = self.list.get(allocation.address.port() as usize) {
            match (allocation.address.ip(), allocation.proto) {
                (IpAddr::V4(..), Proto::Tcp) => slot.tcp_v4.store(false, Ordering::Release),
                (IpAddr::V6(..), Proto::Tcp) => slot.tcp_v6.store(false, Ordering::Release),
                (IpAddr::V4(..), Proto::Udp) => slot.udp_v4.store(false, Ordering::Release),
                (IpAddr::V6(..), Proto::Udp) => slot.udp_v6.store(false, Ordering::Release),
            }
        }
    }
}

impl Allocation {
    pub fn address(&self) -> SocketAddr {
        self.address
    }
}

impl fmt::Debug for Allocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple(type_name::<Self>())
            .field(&self.address)
            .finish()
    }
}

struct Port {
    tcp_v4: AtomicBool,
    tcp_v6: AtomicBool,
    udp_v4: AtomicBool,
    udp_v6: AtomicBool,
}

impl Port {
    const fn new() -> Self {
        Self {
            tcp_v4: AtomicBool::new(false),
            tcp_v6: AtomicBool::new(false),
            udp_v4: AtomicBool::new(false),
            udp_v6: AtomicBool::new(false),
        }
    }
}
