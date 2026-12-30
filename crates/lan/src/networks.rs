//! Через какие сети работаем: только настоящие адаптеры. В VPN и виртуальные сети не уходит ни пакета.

use std::net::Ipv4Addr;

use if_addrs::{IfAddr, Interface};

/// Для проверок: работать только через этот адрес, например `127.0.0.1`.
const ONLY: &str = "ANIMEBOX_LAN";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Network {
    pub own: Ipv4Addr,
    /// Адрес, на который отвечают все в этой сети.
    pub everyone: Ipv4Addr,
}

/// Читает настройки системы, поэтому в async-потоке вызывать нельзя.
pub fn networks() -> Vec<Network> {
    if let Ok(only) = std::env::var(ONLY) {
        return only.parse().map(|own| Network { own, everyone: own }).into_iter().collect();
    }
    let interfaces = if_addrs::get_if_addrs().unwrap_or_else(|error| {
        tracing::warn!("сети не прочитались: {error}");
        Vec::new()
    });
    let real = Real::read();
    let real = interfaces.into_iter().filter(|interface| !interface.is_p2p && real.has(interface));
    real.filter_map(|interface| match interface.addr {
        IfAddr::V4(address) if !address.ip.is_loopback() => {
            address.broadcast.map(|everyone| Network { own: address.ip, everyone })
        }
        _ => None,
    })
    .collect()
}

/// Настоящие адаптеры по данным Windows.
#[cfg(windows)]
struct Real(Vec<String>);

#[cfg(windows)]
impl Real {
    fn read() -> Self {
        const ADAPTERS: &str =
            r"SYSTEM\CurrentControlSet\Control\Class\{4d36e972-e325-11ce-bfc1-08002be10318}";
        let read = || -> windows_registry::Result<Vec<String>> {
            let adapters = windows_registry::LOCAL_MACHINE.open(ADAPTERS)?;
            let real = adapters.keys()?.filter_map(|name| {
                let adapter = adapters.open(name).ok()?;
                let kind = adapter.get_u32("Characteristics").ok()?;
                let device = adapter.get_string("ComponentId").unwrap_or_default();
                is_real(kind, &device).then(|| adapter.get_string("NetCfgInstanceId").ok())?
            });
            Ok(real.collect())
        };
        Self(read().unwrap_or_else(|error| {
            tracing::warn!("адаптеры не прочитались: {error}");
            Vec::new()
        }))
    }

    fn has(&self, interface: &Interface) -> bool {
        self.0.iter().any(|id| id.eq_ignore_ascii_case(&interface.adapter_name))
    }
}

/// `device` нужен ради раздачи Wi-Fi с ноутбука: этот адаптер Windows считает виртуальным.
#[cfg(windows)]
fn is_real(kind: u32, device: &str) -> bool {
    const PHYSICAL: u32 = 0x4;
    kind & PHYSICAL != 0 || device.to_ascii_lowercase().ends_with("vwifimp_wfd")
}

#[cfg(not(windows))]
struct Real;

#[cfg(target_os = "linux")]
impl Real {
    fn read() -> Self {
        Self
    }

    /// За настоящим адаптером стоит устройство, за VPN и мостом — нет.
    fn has(&self, interface: &Interface) -> bool {
        std::path::Path::new("/sys/class/net").join(&interface.name).join("device").exists()
    }
}

#[cfg(target_os = "macos")]
impl Real {
    fn read() -> Self {
        Self
    }

    /// `en` — Wi-Fi и кабель, `bridge100` — раздача интернета с этого Mac. VPN называются `utun` и `ppp`.
    fn has(&self, interface: &Interface) -> bool {
        interface.name.starts_with("en") || interface.name == "bridge100"
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn vpn_adapters_are_never_used() {
        assert!(is_real(0x4, r"PCI\VEN_10EC&DEV_8125"));
        assert!(is_real(0x84, r"USB\VID_0BDA&PID_8153"));
        assert!(is_real(0x1, r"{5d624f94-8850-40c3-a3fa-a4fd2080baf3}\vwifimp_wfd"));
        for vpn in ["Wintun", "ovpn-dco", r"root\tap0901", "NeoAdapter_VPN", "sun_vboxnetadp", "vms_mp"] {
            assert!(!is_real(0x1, vpn), "{vpn}");
        }
        assert!(!is_real(0x29, "ms_agilevpnminiport"));
    }
}
