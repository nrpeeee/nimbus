#[cfg(test)]
pub(crate) mod tests;

use crate::Error;
use std::{ffi::CString, fmt, num::NonZeroU32, str::FromStr};

#[derive(Debug, Clone)]
pub struct BindDevice {
    #[allow(unused)]
    index: NonZeroU32,
    #[allow(unused)]
    name: CString,
}

impl fmt::Display for BindDevice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (index {})", self.name(), self.index)
    }
}

impl BindDevice {
    #[cfg(not(windows))]
    pub fn new_from_name(name: &str) -> crate::Result<Self> {
        let name = CString::new(name).map_err(|_| Error::BindDeviceInvalid)?;

        let index = unsafe { libc::if_nametoindex(name.as_ptr()) };
        let index = NonZeroU32::new(index)
            .ok_or_else(|| Error::BindDeviceInvalidError(std::io::Error::last_os_error()))?;
        Ok(Self { index, name })
    }

    #[cfg(windows)]
    pub fn new_from_name(name: &str) -> crate::Result<Self> {
        use windows_sys::Win32::NetworkManagement::IpHelper::{
            ConvertInterfaceAliasToLuid, ConvertInterfaceLuidToIndex,
        };
        use windows_sys::Win32::NetworkManagement::Ndis::NET_LUID_LH;

        if name.is_empty() {
            return Err(Error::BindDeviceInvalid);
        }
        let c_name = CString::new(name).map_err(|_| Error::BindDeviceInvalid)?;
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();

        let mut luid = NET_LUID_LH { Value: 0 };
        let err = unsafe { ConvertInterfaceAliasToLuid(wide.as_ptr(), &mut luid) };
        if err != 0 {
            return Err(Error::BindDeviceInvalidError(
                std::io::Error::from_raw_os_error(err as i32),
            ));
        }

        let mut if_index: u32 = 0;
        let err = unsafe { ConvertInterfaceLuidToIndex(&luid, &mut if_index) };
        if err != 0 {
            return Err(Error::BindDeviceInvalidError(
                std::io::Error::from_raw_os_error(err as i32),
            ));
        }

        let index = NonZeroU32::new(if_index).ok_or_else(|| {
            Error::BindDeviceInvalidError(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("network interface '{name}' resolved to index 0"),
            ))
        })?;

        Ok(Self {
            index,
            name: c_name,
        })
    }

    pub fn index(&self) -> NonZeroU32 {
        self.index
    }

    pub fn name(&self) -> &str {
        // We constructed from a string so this can't fail
        unsafe { std::str::from_utf8_unchecked(self.name.to_bytes()) }
    }

    #[cfg(target_os = "macos")]
    pub fn bind_sref(&self, sref: &socket2::Socket, is_v6: bool) -> crate::Result<()> {
        if is_v6 {
            sref.bind_device_by_index_v6(Some(self.index))
                .map_err(Error::BindDeviceSetDeviceError)
        } else {
            sref.bind_device_by_index_v4(Some(self.index))
                .map_err(Error::BindDeviceSetDeviceError)
        }
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    pub fn bind_sref(&self, sref: &socket2::Socket, _is_v6: bool) -> crate::Result<()> {
        let name = self.name.as_bytes_with_nul();
        sref.bind_device(Some(name))
            .map_err(Error::BindDeviceSetDeviceError)
    }

    #[cfg(windows)]
    pub fn bind_sref(&self, sref: &socket2::Socket, is_v6: bool) -> crate::Result<()> {
        use std::os::windows::io::AsRawSocket;
        use windows_sys::Win32::Networking::WinSock::{
            IP_UNICAST_IF, IPPROTO_IP, IPPROTO_IPV6, IPV6_UNICAST_IF, SOCKET, SOCKET_ERROR,
            WSAGetLastError, setsockopt,
        };

        fn set_unicast_if(raw: SOCKET, level: i32, optname: i32, val: u32) -> crate::Result<()> {
            let rc = unsafe {
                setsockopt(
                    raw,
                    level,
                    optname,
                    (&val as *const u32).cast::<u8>(),
                    std::mem::size_of::<u32>() as i32,
                )
            };
            if rc == SOCKET_ERROR {
                let wsa_err = unsafe { WSAGetLastError() };
                return Err(Error::BindDeviceSetDeviceError(
                    std::io::Error::from_raw_os_error(wsa_err),
                ));
            }
            Ok(())
        }

        let raw = sref.as_raw_socket() as SOCKET;
        if is_v6 {
            // IPV6_UNICAST_IF expects the interface index in host byte order.
            set_unicast_if(raw, IPPROTO_IPV6, IPV6_UNICAST_IF, self.index.get())?;
            // On dual-stack IPv6 sockets (IPV6_V6ONLY == false), also set IP_UNICAST_IF
            // so IPv4-mapped peers are pinned to the same adapter.
            if !sref.only_v6().unwrap_or(false) {
                // IP_UNICAST_IF expects the interface index in network byte order.
                set_unicast_if(raw, IPPROTO_IP, IP_UNICAST_IF, self.index.get().to_be())?;
            }
        } else {
            // IP_UNICAST_IF expects the interface index in network byte order.
            set_unicast_if(raw, IPPROTO_IP, IP_UNICAST_IF, self.index.get().to_be())?;
        }
        Ok(())
    }
}

impl FromStr for BindDevice {
    type Err = crate::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new_from_name(s)
    }
}
