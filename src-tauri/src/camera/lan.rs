//! Scope camera discovery to verified Windows on-link IPv4 routes.
use std::{
    io,
    mem::size_of,
    net::{Ipv4Addr, UdpSocket},
    os::windows::io::AsRawSocket,
    ptr,
};
use windows_sys::Win32::{
    Foundation::ERROR_BUFFER_OVERFLOW,
    NetworkManagement::{
        IpHelper::{
            GetAdaptersAddresses, GetBestRoute2, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
            GAA_FLAG_SKIP_MULTICAST, IF_TYPE_PPP, IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL,
            IP_ADAPTER_ADDRESSES_LH, MIB_IPFORWARD_ROW2,
        },
        Ndis::IfOperStatusUp,
    },
    Networking::WinSock::{
        setsockopt, IpDadStatePreferred, WSAGetLastError, WSASendMsg, AF_INET, CMSGHDR, IN_ADDR,
        IN_ADDR_0, IN_PKTINFO, IPPROTO_IP, IP_PKTINFO, IP_UNICAST_IF, SOCKADDR_IN, SOCKADDR_INET,
        WSABUF, WSAMSG,
    },
};

// IANA ifType 53 (`IF_TYPE_PROP_VIRTUAL`): Wintun / WireGuard / Tailscale / Clash TUN adapters.
const IF_TYPE_PROP_VIRTUAL: u32 = 53;

fn is_virtual_or_excluded_adapter(if_type: u32) -> bool {
    matches!(
        if_type,
        IF_TYPE_SOFTWARE_LOOPBACK | IF_TYPE_PPP | IF_TYPE_TUNNEL | IF_TYPE_PROP_VIRTUAL
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Interface {
    pub source: Ipv4Addr,
    index: u32,
    prefix: u8,
    metric: u32,
}

impl Interface {
    fn mask(self) -> u32 {
        u32::MAX << (32 - self.prefix)
    }

    fn reaches(self, target: Ipv4Addr) -> bool {
        if !(1..=30).contains(&self.prefix) || self.index == 0 || self.source == target {
            return false;
        }
        let host = u32::from(target);
        let network = u32::from(self.source) & self.mask();
        host & self.mask() == network && host != network && host != (network | !self.mask())
    }

    fn broadcast(self) -> Ipv4Addr {
        Ipv4Addr::from(u32::from(self.source) | !self.mask())
    }

    pub(super) fn pin_unicast_if(self, socket: &UdpSocket) -> io::Result<()> {
        self.pin_raw_unicast_if(socket.as_raw_socket() as usize)
    }

    pub(super) fn pin_raw_unicast_if(self, raw_socket: usize) -> io::Result<()> {
        // On Windows IPv4, IP_UNICAST_IF expects the interface index in network byte order.
        let index_be = self.index.to_be();
        let rc = unsafe {
            setsockopt(
                raw_socket,
                IPPROTO_IP as i32,
                IP_UNICAST_IF as i32,
                (&index_be as *const u32).cast(),
                size_of::<u32>() as i32,
            )
        };
        if rc != 0 {
            Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }))
        } else {
            Ok(())
        }
    }

    pub(super) fn send_discovery(
        self,
        socket: &UdpSocket,
        port: u16,
        packet: &[u8],
    ) -> io::Result<()> {
        socket.set_broadcast(true)?;
        let directed = self.send_on_link(socket, self.broadcast(), port, packet);
        let limited = self.send_on_link(socket, Ipv4Addr::BROADCAST, port, packet);
        let reset = socket.set_broadcast(false);
        directed.or(limited).and(reset)
    }

    pub(super) fn send_on_link(
        self, socket: &UdpSocket, destination: Ipv4Addr, port: u16, packet: &[u8],
    ) -> io::Result<()> {
        #[repr(C)]
        struct Control {
            header: CMSGHDR,
            info: IN_PKTINFO,
        }
        let mut address = sockaddr(destination, port);
        let mut data = WSABUF {
            len: packet.len() as u32,
            buf: packet.as_ptr().cast_mut(),
        };
        let mut control = Control {
            header: CMSGHDR {
                cmsg_len: size_of::<CMSGHDR>() + size_of::<IN_PKTINFO>(),
                cmsg_level: IPPROTO_IP,
                cmsg_type: IP_PKTINFO,
            },
            info: IN_PKTINFO {
                ipi_addr: address_v4(self.source),
                ipi_ifindex: self.index,
            },
        };
        let message = WSAMSG {
            name: (&mut address as *mut SOCKADDR_IN).cast(),
            namelen: size_of::<SOCKADDR_IN>() as i32,
            lpBuffers: &mut data,
            dwBufferCount: 1,
            Control: WSABUF {
                len: size_of::<Control>() as u32,
                buf: (&mut control as *mut Control).cast(),
            },
            dwFlags: 0,
        };
        let mut sent = 0;
        // All buffers remain alive for the synchronous send.
        let result = unsafe {
            WSASendMsg(
                socket.as_raw_socket() as usize,
                &message,
                0,
                &mut sent,
                ptr::null_mut(),
                None,
            )
        };
        if result != 0 {
            // Some third-party NDIS/VPN filters fail WSASendMsg+IP_PKTINFO even when
            // the socket is already bound to `self.source`. Fall back to plain send_to.
            let wsa_error = io::Error::from_raw_os_error(unsafe { WSAGetLastError() });
            return socket
                .send_to(packet, (destination, port))
                .map_err(|_| wsa_error)
                .and_then(|n| {
                    if n == packet.len() {
                        Ok(())
                    } else {
                        Err(io::ErrorKind::WriteZero.into())
                    }
                });
        }
        if sent as usize != packet.len() {
            return Err(io::ErrorKind::WriteZero.into());
        }
        Ok(())
    }
}

fn address_v4(ip: Ipv4Addr) -> IN_ADDR {
    IN_ADDR {
        S_un: IN_ADDR_0 {
            S_addr: u32::from_ne_bytes(ip.octets()),
        },
    }
}

fn sockaddr(ip: Ipv4Addr, port: u16) -> SOCKADDR_IN {
    SOCKADDR_IN {
        sin_family: AF_INET,
        sin_port: port.to_be(),
        sin_addr: address_v4(ip),
        sin_zero: [0; 8],
    }
}

fn on_link_metric(interface: Interface, target: Ipv4Addr) -> Option<u32> {
    let source = SOCKADDR_INET {
        Ipv4: sockaddr(interface.source, 0),
    };
    let destination = SOCKADDR_INET {
        Ipv4: sockaddr(target, 0),
    };
    let mut route = MIB_IPFORWARD_ROW2::default();
    let mut best_source = SOCKADDR_INET::default();
    // Each query is constrained to one interface, independent of the system default route.
    let ok = unsafe {
        GetBestRoute2(
            ptr::null(),
            interface.index,
            &source,
            &destination,
            0,
            &mut route,
            &mut best_source,
        )
    } == 0;
    (ok && route.InterfaceIndex == interface.index
        && unsafe {
            route.NextHop.si_family == AF_INET && route.NextHop.Ipv4.sin_addr.S_un.S_addr == 0
        })
    .then(|| route.Metric.saturating_add(interface.metric))
}

impl Interface {
    fn rank(self) -> (std::cmp::Reverse<u8>, u32) {
        (std::cmp::Reverse(self.prefix), self.metric)
    }
}

pub(super) struct Routes {
    pub same_subnet: bool,
    pub candidates_count: u8,
    pub best: Vec<Interface>,
    pub probe_interfaces: Vec<Interface>,
    pub ambiguous: bool,
}

impl Routes {
    pub(super) fn unique(&self) -> Option<Interface> {
        match self.best.as_slice() {
            [interface] if self.same_subnet && !self.ambiguous => Some(*interface),
            _ => None,
        }
    }

    fn from_candidates(same_subnet: bool, mut candidates: Vec<Interface>) -> Self {
        candidates.sort_by_key(|entry| (entry.rank(), entry.index, entry.source));
        let mut seen = std::collections::HashSet::new();
        candidates.retain(|entry| seen.insert(entry.index));
        let candidates_count = candidates.len().min(u8::MAX as usize) as u8;
        let rank = candidates.first().map(|entry| entry.rank());
        let best: Vec<_> = candidates
            .iter()
            .copied()
            .take_while(|entry| Some(entry.rank()) == rank)
            .take(2)
            .collect();
        // Probe all distinct on-link adapters (up to 4) so a lower-metric virtual
        // NIC on the same subnet cannot shadow the real Wi-Fi/Ethernet interface.
        let probe_interfaces: Vec<_> = candidates.into_iter().take(4).collect();
        Self {
            same_subnet,
            candidates_count,
            ambiguous: best.len() > 1,
            best,
            probe_interfaces,
        }
    }
}

pub(super) fn discover(target: Ipv4Addr) -> Option<Routes> {
    let mut size = 16_384;
    for _ in 0..3 {
        let mut buffer = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
        let head = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // Windows builds all returned linked lists in the aligned, owned buffer.
        let result = unsafe {
            GetAdaptersAddresses(
                u32::from(AF_INET),
                GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER,
                ptr::null(),
                head,
                &mut size,
            )
        };
        if result == ERROR_BUFFER_OVERFLOW && size <= 1024 * 1024 {
            continue;
        }
        if result != 0 {
            return None;
        }
        let mut candidates = Vec::new();
        let mut same_subnet = false;
        let mut current = head;
        while let Some(adapter) = unsafe { current.as_ref() } {
            current = adapter.Next;
            if adapter.OperStatus != IfOperStatusUp
                || is_virtual_or_excluded_adapter(adapter.IfType)
            {
                continue;
            }
            let index = unsafe { adapter.Anonymous1.Anonymous.IfIndex };
            let mut address = adapter.FirstUnicastAddress;
            while let Some(unicast) = unsafe { address.as_ref() } {
                address = unicast.Next;
                if unicast.DadState != IpDadStatePreferred
                    || unicast.Address.iSockaddrLength < size_of::<SOCKADDR_IN>() as i32
                {
                    continue;
                }
                let Some(raw) =
                    (unsafe { unicast.Address.lpSockaddr.cast::<SOCKADDR_IN>().as_ref() })
                else {
                    continue;
                };
                if raw.sin_family != AF_INET {
                    continue;
                }
                let source = Ipv4Addr::from(unsafe { raw.sin_addr.S_un.S_addr }.to_ne_bytes());
                let mut interface = Interface {
                    source,
                    index,
                    prefix: unicast.OnLinkPrefixLength,
                    metric: adapter.Ipv4Metric,
                };
                if !interface.reaches(target) {
                    continue;
                }
                same_subnet = true;
                if let Some(metric) = on_link_metric(interface, target) {
                    interface.metric = metric;
                    candidates.push(interface);
                }
            }
        }
        return Some(Routes::from_candidates(same_subnet, candidates));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    fn interface(source: [u8; 4], index: u32, prefix: u8, metric: u32) -> Interface {
        Interface {
            source: source.into(),
            index,
            prefix,
            metric,
        }
    }

    #[test]
    fn interface_bound_discovery_can_send_over_the_windows_loopback_only() {
        use windows_sys::Win32::NetworkManagement::IpHelper::GetBestInterface;
        let host = Ipv4Addr::LOCALHOST;
        let receiver = UdpSocket::bind((host, 0)).unwrap();
        let sender = UdpSocket::bind((host, 0)).unwrap();
        receiver.set_read_timeout(Some(std::time::Duration::from_secs(1))).unwrap();
        let mut index = 0;
        // SAFETY: the destination is loopback in network byte order and the output is writable.
        let result = unsafe { GetBestInterface(u32::from_ne_bytes(host.octets()), &mut index) };
        assert_eq!(result, 0);
        let link = interface(host.octets(), index, 8, 1);
        link.pin_unicast_if(&sender).unwrap();
        link.send_on_link(&sender, host, receiver.local_addr().unwrap().port(), b"fixture").unwrap();
        let mut buf = [0; 16];
        let (len, from) = receiver.recv_from(&mut buf).unwrap();
        assert_eq!(from, sender.local_addr().unwrap());
        assert_eq!(&buf[..len], b"fixture");
        assert!(is_virtual_or_excluded_adapter(IF_TYPE_PROP_VIRTUAL));
        assert!(is_virtual_or_excluded_adapter(IF_TYPE_TUNNEL));
        assert!(!is_virtual_or_excluded_adapter(6)); // Ethernet
        assert!(!is_virtual_or_excluded_adapter(71)); // IEEE 802.11 Wi-Fi
    }

    #[test]
    fn effective_lan_interface_beats_vpn_default_and_handles_overlapping_networks() {
        let target = Ipv4Addr::new(192, 168, 40, 130);
        let wifi = interface([192, 168, 40, 129], 1, 25, 30);
        let ethernet = interface([192, 168, 40, 2], 2, 24, 10);
        let vpn = interface([10, 20, 30, 40], 3, 0, 1);
        let rank = |routes: &[Interface]| Routes::from_candidates(true, routes.iter().copied()
            .filter(|entry| entry.reaches(target)).collect());
        assert_eq!(rank(&[vpn, ethernet, wifi]).best, [wifi]);
        assert_eq!(rank(&[vpn, ethernet, wifi]).probe_interfaces, [wifi, ethernet]);
        assert_eq!(rank(&[vpn, ethernet, wifi]).unique(), Some(wifi));
        assert!(Routes::from_candidates(false, vec![]).unique().is_none());
        assert!(Routes::from_candidates(true, vec![]).unique().is_none());
        assert_eq!(wifi.broadcast(), Ipv4Addr::new(192, 168, 40, 255));
        assert_eq!(rank(&[vpn, ethernet]).best, [ethernet]);
        assert!(rank(&[vpn]).best.is_empty());
    }

    #[test]
    fn equal_routes_and_host_only_networks_do_not_send_broadcast() {
        let target = Ipv4Addr::new(10, 1, 10, 20);
        let first = interface([10, 1, 10, 10], 1, 24, 4);
        let mut second = interface([10, 1, 10, 11], 2, 24, 4);
        let third = interface([10, 1, 10, 12], 4, 24, 4);
        let ranked = Routes::from_candidates(true, vec![third, second, first, first]);
        assert!(ranked.ambiguous);
        assert!(ranked.unique().is_none());
        assert_eq!(ranked.best, [first, second]);
        assert_eq!(ranked.candidates_count, 3);
        second.metric = 3;
        assert_eq!(Routes::from_candidates(true, vec![first, second]).best, [second]);
        assert!(!interface([10, 1, 10, 21], 3, 31, 0).reaches(target));
    }
}
