pub const VIRTUAL_IFACE_PREFIXES: &[&str] = &[
    "utun",
    "awdl",
    "llw",
    "bridge",
    "lo",
    "tun",
    "tap",
    "docker",
    "veth",
    "virbr",
    "vmnet",
    "vboxnet",
    "tailscale",
    "wg",
    "zt",
    "anpi",
    "ap",
    "p2p",
    "vethernet",
    "wintun",
    "loopback",
];

pub fn is_virtual_interface_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    VIRTUAL_IFACE_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(prefix))
}
