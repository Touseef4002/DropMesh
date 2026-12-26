use std::{
    collections::BTreeMap,
    io,
    net::{Ipv4Addr, SocketAddrV4},
    time::{Duration, Instant},
};

use mdns_sd::{IfKind, ServiceDaemon, ServiceEvent, ServiceInfo};

const SERVICE: &str = "_dropmesh._tcp.local.";

pub(crate) struct Nearby {
    daemon: ServiceDaemon,
    registered: Option<String>,
}

impl Nearby {
    fn bind(ip: Ipv4Addr) -> io::Result<Self> {
        if !(ip.is_private() || ip.is_loopback()) {
            return Err(io::Error::other("Select a local IPv4 interface"));
        }
        let service = Self {
            daemon: ServiceDaemon::new().map_err(io::Error::other)?,
            registered: None,
        };
        service
            .daemon
            .disable_interface(IfKind::All)
            .map_err(io::Error::other)?;
        service
            .daemon
            .enable_interface(IfKind::Addr(ip.into()))
            .map_err(io::Error::other)?;
        Ok(service)
    }

    pub fn advertise(endpoint: SocketAddrV4) -> io::Result<Self> {
        let mut service = Self::bind(*endpoint.ip())?;
        let id = format!("dm-{}", &crate::secret()[..12]);
        let mut info = ServiceInfo::new(
            SERVICE,
            &id,
            &format!("{id}.local."),
            endpoint.ip().to_string(),
            endpoint.port(),
            &[("v", "1")][..],
        )
        .map_err(io::Error::other)?;
        info.set_host_ttl(15).map_err(io::Error::other)?;
        info.set_other_ttl(15).map_err(io::Error::other)?;
        service.registered = Some(info.get_fullname().to_owned());
        service.daemon.register(info).map_err(io::Error::other)?;
        Ok(service)
    }
}

impl Drop for Nearby {
    fn drop(&mut self) {
        if let Some(name) = &self.registered
            && let Ok(done) = self.daemon.unregister(name)
        {
            let _ = done.recv_timeout(Duration::from_millis(200));
        }
        let _ = self.daemon.shutdown();
    }
}

fn candidate(local: Ipv4Addr, ip: Ipv4Addr, port: u16, version: Option<&str>) -> bool {
    version == Some("1")
        && !matches!(port, 0 | 443)
        && ((local.is_private() && ip.is_private() && ip != local)
            || (local.is_loopback() && ip == local))
}

pub fn nearby(local: Ipv4Addr) -> io::Result<Vec<SocketAddrV4>> {
    let service = Nearby::bind(local)?;
    let events = service.daemon.browse(SERVICE).map_err(io::Error::other)?;
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut endpoints = BTreeMap::new();
    while Instant::now() < deadline {
        match events.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(ServiceEvent::ServiceResolved(info)) => {
                let name = info.get_fullname();
                endpoints.remove(name);
                if endpoints.len() < 32 {
                    for ip in info.get_addresses_v4() {
                        if candidate(local, ip, info.get_port(), info.get_property_val_str("v")) {
                            endpoints
                                .insert(name.to_owned(), SocketAddrV4::new(ip, info.get_port()));
                            break;
                        }
                    }
                }
            }
            Ok(ServiceEvent::ServiceRemoved(_, name)) => {
                endpoints.remove(&name);
            }
            Err(_) => break,
            _ => {}
        }
    }
    let mut result: Vec<_> = endpoints.into_values().collect();
    result.sort_unstable();
    result.dedup();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_filters_untrusted_hints() {
        let local = Ipv4Addr::new(192, 168, 1, 1);
        let other = Ipv4Addr::new(192, 168, 1, 2);
        assert!(candidate(local, other, 8443, Some("1")));
        for ip in [
            local,
            Ipv4Addr::LOCALHOST,
            Ipv4Addr::UNSPECIFIED,
            Ipv4Addr::new(8, 8, 8, 8),
        ] {
            assert!(!candidate(local, ip, 8443, Some("1")));
        }
        for port in [0, 443] {
            assert!(!candidate(local, other, port, Some("1")));
        }
        for version in [None, Some("2")] {
            assert!(!candidate(local, other, 8443, version));
        }
    }

    #[test]
    #[ignore = "requires local multicast"]
    fn loopback_advertisement_withdraws() {
        let ip = Ipv4Addr::LOCALHOST;
        let listener = std::net::TcpListener::bind((ip, 0)).unwrap();
        let endpoint = SocketAddrV4::new(ip, listener.local_addr().unwrap().port());
        let registration = Nearby::advertise(endpoint).unwrap();
        assert!(nearby(ip).unwrap().contains(&endpoint));
        drop(registration);
        assert!(!nearby(ip).unwrap().contains(&endpoint));
    }
}
