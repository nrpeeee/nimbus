#[cfg(not(windows))]
use std::{net::SocketAddr, time::Duration};

use network_interface::{NetworkInterface, NetworkInterfaceConfig};
#[cfg(not(windows))]
use tokio::time::timeout;

use crate::BindDevice;
#[cfg(not(windows))]
use crate::{ConnectOpts, tcp_connect};

pub fn find_localhost_name() -> String {
    let nics = NetworkInterface::show().unwrap();
    nics.into_iter()
        .find(|nic| nic.addr.iter().any(|a| a.ip().is_loopback()))
        .map(|nic| nic.name)
        .expect("expected to find loopback interface")
}

#[cfg(not(windows))]
const TIMEOUT: Duration = Duration::from_secs(1);

#[cfg(not(windows))]
#[tokio::test]
async fn test_bind_to_device() {
    let bd_name = find_localhost_name();
    println!("localhost interface name: {bd_name}");
    let bd = BindDevice::new_from_name(&bd_name).expect("expected to create BindDevice");
    println!("bd: {bd:?}");
    let test_addr: SocketAddr = "1.1.1.1:80".parse().unwrap();
    drop(
        timeout(TIMEOUT, tcp_connect(test_addr, ConnectOpts::default()))
            .await
            .expect("unexpected timeout")
            .expect("expected to connect without BD"),
    );

    println!("connected successfully. now will try with bind_device");

    let res = timeout(
        TIMEOUT,
        tcp_connect(
            test_addr,
            ConnectOpts {
                bind_device: Some(&bd),
                ..Default::default()
            },
        ),
    )
    .await;

    #[cfg(target_os = "macos")]
    match &res {
        Ok(Ok(_)) => panic!("expected an error"),
        Ok(Err(e)) => {
            println!("error: {e:#}");
        }
        Err(_) => {
            panic!("unexpected timeout")
        }
    }

    #[cfg(not(target_os = "macos"))]
    match &res {
        Ok(Ok(_)) => panic!("expected an error"),
        Ok(Err(e)) => {
            println!("error: {e:#}");
        }
        Err(_) => {
            println!(
                "timeout, this is expected on linux, as SO_BINDTODEVICE would route the packet via lo"
            )
        }
    }
}

#[cfg(windows)]
mod windows_tests {
    use super::*;
    use crate::{BindOpts, Error, TcpListener, UdpSocket};
    use socket2::{Domain, Protocol, Socket, Type};
    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{
        IP_UNICAST_IF, IPPROTO_IP, IPPROTO_IPV6, IPV6_UNICAST_IF, SOCKET, SOCKET_ERROR,
        WSAGetLastError, getsockopt,
    };

    fn get_unicast_if(sock: &Socket, level: i32, optname: i32) -> std::io::Result<u32> {
        let mut val: u32 = 0;
        let mut len: i32 = std::mem::size_of::<u32>() as i32;
        let rc = unsafe {
            getsockopt(
                sock.as_raw_socket() as SOCKET,
                level,
                optname,
                (&mut val as *mut u32).cast::<u8>(),
                &mut len,
            )
        };
        if rc == SOCKET_ERROR {
            let err = unsafe { WSAGetLastError() };
            return Err(std::io::Error::from_raw_os_error(err));
        }
        Ok(val)
    }

    #[test]
    fn test_windows_nonexistent_and_invalid_adapter_fail_closed() {
        assert!(matches!(
            BindDevice::new_from_name("nonexistent_nimbus_vpn_adapter_999"),
            Err(Error::BindDeviceInvalidError(_))
        ));
        assert!(matches!(
            BindDevice::new_from_name(""),
            Err(Error::BindDeviceInvalid)
        ));
        assert!(matches!(
            BindDevice::new_from_name("bad\0name"),
            Err(Error::BindDeviceInvalid)
        ));
    }

    #[test]
    fn test_windows_resolves_real_adapter_and_sets_unicast_if() {
        let nics = NetworkInterface::show().expect("enumerate Windows network interfaces");
        let nic = nics
            .iter()
            .find(|n| !n.name.is_empty() && n.index > 0)
            .expect("expected at least one Windows network interface");

        let bd = BindDevice::new_from_name(&nic.name)
            .expect("expected real Windows interface alias to resolve");
        assert_eq!(bd.name(), nic.name);
        assert_eq!(bd.index().get(), nic.index);
        assert!(bd.to_string().contains(&nic.name));

        // 1. IPv4 socket -> setsockopt(IP_UNICAST_IF) takes network byte order (to_be),
        // and Windows getsockopt(IP_UNICAST_IF) returns the decoded host-order index.
        let v4 = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).unwrap();
        bd.bind_sref(&v4, false).expect("bind IPv4 socket");
        let got_v4 = get_unicast_if(&v4, IPPROTO_IP, IP_UNICAST_IF).unwrap();
        assert_eq!(got_v4, bd.index().get());

        // 2. IPv6-only socket -> setsockopt/getsockopt(IPV6_UNICAST_IF) uses host byte order.
        let v6_only = Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::UDP)).unwrap();
        v6_only.set_only_v6(true).unwrap();
        bd.bind_sref(&v6_only, true).expect("bind IPv6-only socket");
        let got_v6 = get_unicast_if(&v6_only, IPPROTO_IPV6, IPV6_UNICAST_IF).unwrap();
        assert_eq!(got_v6, bd.index().get());

        // 3. Dual-stack IPv6 socket -> sets BOTH IPV6_UNICAST_IF (host) AND IP_UNICAST_IF (network).
        let dual = Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::UDP)).unwrap();
        dual.set_only_v6(false).unwrap();
        bd.bind_sref(&dual, true).expect("bind dual-stack socket");
        let got_dual_v6 = get_unicast_if(&dual, IPPROTO_IPV6, IPV6_UNICAST_IF).unwrap();
        let got_dual_v4 = get_unicast_if(&dual, IPPROTO_IP, IP_UNICAST_IF).unwrap();
        assert_eq!(got_dual_v6, bd.index().get());
        assert_eq!(got_dual_v4, bd.index().get());
    }

    #[tokio::test]
    async fn test_windows_dualstack_udp_and_tcp_bind_with_device() {
        let name = find_localhost_name();
        let bd = BindDevice::new_from_name(&name).expect("resolve loopback interface");
        let opts = BindOpts {
            request_dualstack: true,
            reuseport: false,
            device: Some(&bd),
        };
        let udp = UdpSocket::bind_udp(SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0)), opts)
            .expect("bind dual-stack UDP socket to interface");
        assert!(udp.is_dualstack());

        let tcp_v4 = TcpListener::bind_tcp(
            SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
            BindOpts {
                request_dualstack: false,
                reuseport: false,
                device: Some(&bd),
            },
        )
        .expect("bind IPv4 TCP listener to interface");
        assert!(tcp_v4.bind_addr().port() > 0);
    }
}
