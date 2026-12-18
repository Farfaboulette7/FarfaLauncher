//! Interface réseau des émulateurs Switch (Eden, Citron… : `[Services] network_interface` de
//! `qt-config.ini`) : la même que celle par où le launcher joint le serveur. Sinon l'émulateur
//! garde un nom périmé (`wlan0` après un passage au câble, `tailscale0`…) et les salons coupent.

use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::time::Duration;

/// Nom de l'interface (tel que l'émulateur le liste) par où passe le trafic vers `base`.
pub async fn used_for(base: &str) -> Option<String> {
    let url = url::Url::parse(base).ok()?;
    let target = (url.host_str()?.to_string(), url.port_or_known_default()?);
    let mut ip = local_ip(target).await?;
    // Serveur joint par le VPN (adresse Tailscale 100.64/10) : les salons passent, eux, par Internet.
    if is_tailscale(ip) {
        ip = local_ip(("1.1.1.1".to_string(), 53)).await?;
    }
    name_of(ip)
}

/// Adresse locale que le système choisirait vers `target` (UDP `connect` : aucun paquet envoyé).
async fn local_ip(target: (String, u16)) -> Option<Ipv4Addr> {
    let sock = tokio::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await.ok()?;
    tokio::time::timeout(Duration::from_secs(3), sock.connect(target)).await.ok()?.ok()?;
    match sock.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

fn is_tailscale(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 100 && (64..128).contains(&b)
}

/// Écrit l'interface dans `…/user/config/qt-config.ini` (`nand` : `…/user/nand`), si elle change.
pub fn write(nand: &Path, name: &str) {
    // shortcut: un nom qui demanderait l'échappement de Qt (`,` `"` `\` `;` `=`, espaces au bord, retour à la ligne) n'est pas écrit.
    if name.is_empty() || name.trim() != name || name.contains([',', '"', '\\', ';', '=']) || name.chars().any(char::is_control) {
        return;
    }
    let Some(ini) = nand.parent().map(|u| u.join("config").join("qt-config.ini")) else { return };
    let Ok(old) = std::fs::read_to_string(&ini) else { return };
    let new = crate::language::set_ini(&old, "Services.network_interface\\default", "false");
    let new = crate::language::set_ini(&new, "Services.network_interface", name);
    if new != old {
        match crate::safe_file::write_atomic(&ini, new) {
            Ok(()) => tracing::info!("interface réseau de l'émulateur : « {name} »"),
            Err(e) => tracing::warn!("interface réseau de l'émulateur non écrite: {e}"),
        }
    }
}

/// Nom de l'interface qui porte `ip` (getifaddrs, comme Eden sous Linux et macOS).
#[cfg(unix)]
fn name_of(ip: Ipv4Addr) -> Option<String> {
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return None;
    }
    let mut found = None;
    let mut cur = list;
    while !cur.is_null() {
        let ifa = unsafe { &*cur };
        if !ifa.ifa_addr.is_null() && i32::from(unsafe { (*ifa.ifa_addr).sa_family }) == libc::AF_INET {
            let sin = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_in) };
            if Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr)) == ip {
                found = Some(unsafe { std::ffi::CStr::from_ptr(ifa.ifa_name) }.to_string_lossy().into_owned());
                break;
            }
        }
        cur = ifa.ifa_next;
    }
    unsafe { libc::freeifaddrs(list) };
    found
}

/// Nom de l'interface qui porte `ip` (GetAdaptersAddresses, `FriendlyName` comme Eden sous Windows).
#[cfg(windows)]
fn name_of(ip: Ipv4Addr) -> Option<String> {
    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH};
    use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size: u32 = 16 * 1024;
    let mut buf: Vec<u64> = Vec::new(); // u64 : alignement des structures
    let mut ok = false;
    for _ in 0..3 {
        buf = vec![0u64; (size as usize).div_ceil(8)];
        let r = unsafe { GetAdaptersAddresses(u32::from(AF_INET), flags, std::ptr::null(), buf.as_mut_ptr().cast(), &mut size) };
        if r == NO_ERROR {
            ok = true;
            break;
        }
        if r != ERROR_BUFFER_OVERFLOW {
            return None;
        }
    }
    if !ok {
        return None;
    }
    let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
    while !cur.is_null() {
        let a = unsafe { &*cur };
        let mut u = a.FirstUnicastAddress;
        while !u.is_null() {
            let sa = unsafe { (*u).Address.lpSockaddr };
            if !sa.is_null() && unsafe { (*sa).sa_family } == AF_INET {
                let sin = unsafe { &*(sa as *const SOCKADDR_IN) };
                if Ipv4Addr::from(u32::from_be(unsafe { sin.sin_addr.S_un.S_addr })) == ip && !a.FriendlyName.is_null() {
                    let p = a.FriendlyName;
                    let len = (0..).take_while(|&i| unsafe { *p.add(i) } != 0).count();
                    return Some(String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, len) }));
                }
            }
            u = unsafe { (*u).Next };
        }
        cur = a.Next;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tailscale_range() {
        assert!(is_tailscale(Ipv4Addr::new(100, 64, 0, 1)));
        assert!(is_tailscale(Ipv4Addr::new(100, 127, 255, 254)));
        assert!(!is_tailscale(Ipv4Addr::new(100, 128, 0, 1)));
        assert!(!is_tailscale(Ipv4Addr::new(192, 168, 1, 20)));
    }

    #[tokio::test]
    async fn loopback_is_found_by_its_route() {
        let name = used_for("http://127.0.0.1:8080").await;
        assert!(name.is_some_and(|n| !n.is_empty()));
    }

    #[test]
    fn write_sets_the_interface_and_skips_odd_names() {
        let dir = std::env::temp_dir().join(format!("farfa-net-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("user/config")).unwrap();
        let ini = dir.join("user/config/qt-config.ini");
        std::fs::write(&ini, "[Services]\nnetwork_interface\\default=false\nnetwork_interface=wlan0\n").unwrap();
        write(&dir.join("user/nand"), "eno1");
        assert!(std::fs::read_to_string(&ini).unwrap().contains("network_interface=eno1"));
        write(&dir.join("user/nand"), "a,b");
        assert!(std::fs::read_to_string(&ini).unwrap().contains("network_interface=eno1"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
