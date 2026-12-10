//! Network facts: LAN address, adapters, listening sockets (port -> pid + bind address), HTTP health probes.
use serde::Serialize;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, UdpSocket};
use std::time::Duration;

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Interface {
    pub name: String,
    pub ip: String,
    /// "wifi" | "ethernet" | "other"
    pub kind: String,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct NetInfo {
    /// Preferred LAN IPv4 (None when offline).
    pub ip: Option<String>,
    pub interface: Option<Interface>,
    pub interfaces: Vec<Interface>,
}

#[derive(Clone, Debug)]
pub struct Listener {
    pub port: u16,
    pub addr: IpAddr,
    pub pid: u32,
}

/// Where a listener accepts connections from.
pub fn bind_scope(addrs: &[IpAddr]) -> &'static str {
    if addrs.iter().any(|a| a.is_unspecified()) { "all" }
    else if !addrs.is_empty() && addrs.iter().all(|a| a.is_loopback()) { "localhost" }
    else if addrs.is_empty() { "none" }
    else { "specific" }
}

/// The IPv4 the OS would use for the default route. No packet is sent: UDP `connect` only picks a route.
fn default_route_ip() -> Option<Ipv4Addr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:80").ok()?; // TEST-NET-1, never actually contacted
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(v4) if !v4.is_loopback() && !v4.is_unspecified() => Some(v4),
        _ => None,
    }
}

pub fn net_info(preferred: &str) -> NetInfo {
    let interfaces = adapters();
    let chosen = if !preferred.is_empty() {
        interfaces.iter().find(|i| i.name == preferred).cloned()
    } else {
        None
    }
    .or_else(|| {
        let ip = default_route_ip()?.to_string();
        Some(interfaces.iter().find(|i| i.ip == ip).cloned().unwrap_or(Interface { name: "Network".into(), ip, kind: "other".into() }))
    })
    .or_else(|| interfaces.iter().find(|i| i.kind != "other").cloned());
    NetInfo { ip: chosen.as_ref().map(|i| i.ip.clone()), interface: chosen, interfaces }
}

/// Probes an HTTP endpoint; any response below 500 counts as healthy.
pub fn http_ok(url: &str) -> bool {
    let rest = match url.strip_prefix("http://") { Some(r) => r, None => return false };
    let (hostport, path) = match rest.find('/') { Some(i) => (&rest[..i], &rest[i..]), None => (rest, "/") };
    let addr: Option<SocketAddr> = {
        use std::net::ToSocketAddrs;
        let hp = if hostport.contains(':') { hostport.to_string() } else { format!("{hostport}:80") };
        hp.to_socket_addrs().ok().and_then(|mut a| a.next())
    };
    let Some(addr) = addr else { return false };
    let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_secs(2)) else { return false };
    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
    let req = format!("GET {path} HTTP/1.0\r\nHost: {hostport}\r\nUser-Agent: LocalDock\r\nConnection: close\r\n\r\n");
    if s.write_all(req.as_bytes()).is_err() { return false; }
    let mut buf = [0u8; 64];
    let n = s.read(&mut buf).unwrap_or(0);
    parse_status(&buf[..n]).map(|c| c < 500).unwrap_or(false)
}

fn parse_status(head: &[u8]) -> Option<u16> {
    let line = std::str::from_utf8(head).ok()?;
    let mut it = line.split_whitespace();
    if !it.next()?.starts_with("HTTP/") { return None; }
    it.next()?.parse().ok()
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::NetworkManagement::IpHelper::*;
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN};
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};

    fn table(af: u16) -> Vec<u8> {
        let mut size: u32 = 0;
        unsafe {
            GetExtendedTcpTable(std::ptr::null_mut(), &mut size, 0, af as u32, TCP_TABLE_OWNER_PID_LISTENER, 0);
            for _ in 0..3 {
                let mut buf = vec![0u8; size as usize + 512];
                size = buf.len() as u32;
                if GetExtendedTcpTable(buf.as_mut_ptr() as *mut c_void, &mut size, 0, af as u32, TCP_TABLE_OWNER_PID_LISTENER, 0) == 0 {
                    return buf;
                }
            }
        }
        vec![]
    }

    pub fn listeners() -> Vec<Listener> {
        let mut out = vec![];
        let b4 = table(AF_INET);
        if b4.len() >= 4 {
            let t = b4.as_ptr() as *const MIB_TCPTABLE_OWNER_PID;
            unsafe {
                let n = (*t).dwNumEntries as usize;
                let rows = std::slice::from_raw_parts((*t).table.as_ptr(), n);
                for r in rows {
                    out.push(Listener {
                        port: u16::from_be(r.dwLocalPort as u16),
                        addr: IpAddr::V4(Ipv4Addr::from(u32::from_be(r.dwLocalAddr))),
                        pid: r.dwOwningPid,
                    });
                }
            }
        }
        let b6 = table(AF_INET6);
        if b6.len() >= 4 {
            let t = b6.as_ptr() as *const MIB_TCP6TABLE_OWNER_PID;
            unsafe {
                let n = (*t).dwNumEntries as usize;
                let rows = std::slice::from_raw_parts((*t).table.as_ptr(), n);
                for r in rows {
                    out.push(Listener {
                        port: u16::from_be(r.dwLocalPort as u16),
                        addr: IpAddr::V6(Ipv6Addr::from(r.ucLocalAddr)),
                        pid: r.dwOwningPid,
                    });
                }
            }
        }
        out
    }

    pub fn process_name(pid: u32) -> Option<String> {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() { return None; }
            let mut buf = [0u16; 520];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
            CloseHandle(h);
            if ok == 0 { return None; }
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            Some(full.rsplit('\\').next().unwrap_or(&full).to_string())
        }
    }

    pub fn adapters() -> Vec<Interface> {
        let mut out = vec![];
        let mut size: u32 = 16 * 1024;
        let mut buf: Vec<u8>;
        unsafe {
            loop {
                buf = vec![0u8; size as usize];
                let r = GetAdaptersAddresses(
                    AF_INET as u32,
                    GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER,
                    std::ptr::null(),
                    buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
                    &mut size,
                );
                if r == 0 { break; }
                if r != 111 /* ERROR_BUFFER_OVERFLOW */ || size > 1 << 20 { return out; }
            }
            let mut a = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
            while !a.is_null() {
                let ad = &*a;
                a = ad.Next;
                if ad.OperStatus != 1 /* IfOperStatusUp */ { continue; }
                let kind = match ad.IfType { 71 => "wifi", 6 => "ethernet", _ => "other" };
                if ad.IfType == 24 /* loopback */ { continue; }
                let name = wide(ad.FriendlyName);
                let desc = wide(ad.Description).to_lowercase();
                // Virtual switches (Hyper-V, WSL, VirtualBox, VMware) are not reachable from other Wi-Fi devices.
                let lname = name.to_lowercase();
                let virt = ["vethernet", "virtualbox", "vmware", "wsl", "hyper-v", "loopback", "tap-", "tailscale", "zerotier"]
                    .iter().any(|k| lname.contains(k) || desc.contains(k));
                let mut u = ad.FirstUnicastAddress;
                while !u.is_null() {
                    let ua = &*u;
                    u = ua.Next;
                    let sa = ua.Address.lpSockaddr;
                    if sa.is_null() || (*sa).sa_family != AF_INET { continue; }
                    let sin = &*(sa as *const SOCKADDR_IN);
                    let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.S_un.S_addr));
                    if ip.is_loopback() || ip.is_link_local() { continue; }
                    out.push(Interface { name: name.clone(), ip: ip.to_string(), kind: if virt { "other".into() } else { kind.into() } });
                }
            }
        }
        out
    }

    unsafe fn wide(p: *const u16) -> String {
        if p.is_null() { return String::new(); }
        let mut n = 0;
        while *p.add(n) != 0 { n += 1; }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
    }

    static mut WAKE: Option<fn()> = None;

    unsafe extern "system" fn on_change(_ctx: *const c_void, _row: *const MIB_IPINTERFACE_ROW, _t: MIB_NOTIFICATION_TYPE) {
        if let Some(f) = WAKE { f() }
    }

    /// Event-driven network change notification (no polling). Calls `wake` on any interface change.
    pub fn watch_changes(wake: fn()) {
        unsafe {
            WAKE = Some(wake);
            let mut h: HANDLE = std::ptr::null_mut();
            NotifyIpInterfaceChange(AF_UNSPEC, Some(on_change), std::ptr::null(), 0, &mut h);
            // Handle intentionally kept for the app's lifetime.
        }
    }
}

#[cfg(windows)]
pub use win::{adapters, listeners, process_name, watch_changes};

#[cfg(not(windows))]
pub fn listeners() -> Vec<Listener> { vec![] }
#[cfg(not(windows))]
pub fn process_name(_pid: u32) -> Option<String> { None }
#[cfg(not(windows))]
pub fn adapters() -> Vec<Interface> { vec![] }
#[cfg(not(windows))]
pub fn watch_changes(_wake: fn()) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope() {
        let lo: IpAddr = "127.0.0.1".parse().unwrap();
        let any: IpAddr = "::".parse().unwrap();
        assert_eq!(bind_scope(&[lo]), "localhost");
        assert_eq!(bind_scope(&[lo, any]), "all");
        assert_eq!(bind_scope(&[]), "none");
    }

    #[test]
    fn status_line() {
        assert_eq!(parse_status(b"HTTP/1.1 204 No Content\r\n"), Some(204));
        assert_eq!(parse_status(b"garbage"), None);
    }

    #[test]
    fn sees_own_listener() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let found = listeners().into_iter().find(|x| x.port == port).expect("listener visible");
        assert_eq!(found.pid, std::process::id());
        assert!(found.addr.is_loopback());
    }
}
