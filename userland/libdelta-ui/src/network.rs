//! What Settings and the network tools say about the network card.

use core::fmt::Write;

use delta_abi::{
    NET_ATHEROS, NET_ATHEROS_FAST, NET_E100, NET_E1000, NET_IGB, NET_MANUAL, NET_OFF, NET_RTL8139,
    NET_RTL8169, NET_USB, NetStatus,
};

use crate::Text;
use crate::i18n::tr;

/// Name of the kind of card in [`NetStatus::card`].
pub fn card_name(card: u8) -> &'static str {
    match u32::from(card) {
        NET_E1000 => "Intel PRO/1000",
        NET_IGB => "Intel I210 / 82575",
        NET_E100 => "Intel PRO/100",
        NET_RTL8139 => "Realtek RTL8139",
        NET_RTL8169 => "Realtek RTL8101E / 8168",
        NET_ATHEROS => "Atheros AR8131",
        NET_ATHEROS_FAST => "Atheros AR8132",
        NET_USB => tr("USB Tethering / Ethernet", "Tethering USB / Ethernet"),
        _ => tr("Network card", "Karta sieciowa"),
    }
}

/// How the computer got its address.
pub fn mode_name(mode: u8) -> &'static str {
    match mode {
        NET_MANUAL => tr("Fixed address", "Stały adres"),
        NET_OFF => tr("Off", "Wyłączona"),
        _ => tr("Automatic (DHCP)", "Automatycznie (DHCP)"),
    }
}

/// `a.b.c.d`, or a dash for none.
pub fn address(ip: [u8; 4]) -> Text<16> {
    if ip == [0; 4] {
        return Text::from("–");
    }
    let mut text = Text::default();
    let [a, b, c, d] = ip;
    let _ = write!(text, "{a}.{b}.{c}.{d}");
    text
}

/// Rows of names and values that describe the card.
pub fn rows(status: &NetStatus) -> [(&'static str, Text<40>); 9] {
    let mut rows: [(&'static str, Text<40>); 9] = Default::default();
    let mut put = |i: usize, name, value: &str| rows[i] = (name, Text::from(value));
    put(0, tr("Card", "Karta"), card_name(status.card));
    let cable = match status.link {
        0 => tr("Not connected", "Nie podłączony"),
        _ => tr("Connected", "Podłączony"),
    };
    put(1, tr("Cable", "Kabel"), cable);
    put(2, tr("Settings", "Ustawienia"), mode_name(status.mode));
    put(3, tr("Address", "Adres"), &address(status.address));
    put(4, tr("Mask", "Maska"), &address(status.mask));
    put(5, tr("Gateway", "Brama"), &address(status.gateway));
    put(6, tr("DNS server", "Serwer DNS"), &address(status.dns));
    let mut mac = Text::<40>::default();
    let [a, b, c, d, e, f] = status.mac;
    let _ = write!(mac, "{a:02X}:{b:02X}:{c:02X}:{d:02X}:{e:02X}:{f:02X}");
    rows[7] = (tr("Hardware address", "Adres sprzętowy"), mac);
    let mut frames = Text::<40>::default();
    let _ = write!(frames, "{} / {}", status.received, status.sent);
    rows[8] = (tr("Frames in / out", "Ramki odebrane / wysłane"), frames);
    rows
}
