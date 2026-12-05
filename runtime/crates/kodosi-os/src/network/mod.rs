use std::{
    io,
    net::{Ipv4Addr, SocketAddrV4, UdpSocket},
    time::Duration,
};

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
use android as imp;
#[cfg(target_os = "ios")]
mod ios;
#[cfg(target_os = "ios")]
use ios as imp;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as imp;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as imp;
#[cfg(all(unix, not(target_os = "ios")))]
mod unix;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as imp;

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod service;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub use service::carry_as_screen_sharing;

pub type Hardware = [u8; 6];

const WAKE_PORT: u16 = 9;
const ROUNDS: usize = 3;
const BETWEEN_ROUNDS: Duration = Duration::from_millis(100);
const LONGEST_PREFIX: u8 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Medium {
    Cable,
    Radio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wakes {
    On,
    Off,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub index: u32,
    pub medium: Medium,
    pub hardware: Option<Hardware>,
    pub address: Ipv4Addr,
    pub prefix: u8,
    pub router: Option<Hardware>,
    pub wakes: Wakes,
}

impl Link {
    pub fn broadcast(&self) -> Ipv4Addr {
        let mask = u32::MAX
            .checked_shl(32 - u32::from(self.prefix))
            .unwrap_or(0);
        Ipv4Addr::from_bits(self.address.to_bits() | !mask)
    }
}

pub fn links() -> Vec<Link> {
    let mut links = imp::links();
    links.retain(|link| (1..=LONGEST_PREFIX).contains(&link.prefix));
    links
}

pub fn fast_startup() -> bool {
    imp::fast_startup()
}

// Some network cards wake only when the magic packet carries an empty password field.
pub fn wake(from: &Link, sleepers: &[Hardware]) -> io::Result<()> {
    let socket = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )?;
    socket.set_broadcast(true)?;
    socket.bind(&SocketAddrV4::new(from.address, 0).into())?;
    // Without this, macOS sends the limited broadcast out of the card with the default route.
    #[cfg(unix)]
    if let Some(index) = std::num::NonZeroU32::new(from.index) {
        drop(socket.bind_device_by_index_v4(Some(index)));
    }
    let socket = UdpSocket::from(socket);
    let network = SocketAddrV4::new(from.broadcast(), WAKE_PORT);
    let everywhere = SocketAddrV4::new(Ipv4Addr::BROADCAST, WAKE_PORT);
    for round in 0..ROUNDS {
        if round > 0 {
            std::thread::sleep(BETWEEN_ROUNDS);
        }
        for sleeper in sleepers {
            let packet = magic_packet(*sleeper);
            for form in [&packet[..], &packet[..PLAIN]] {
                socket.send_to(form, network)?;
                drop(socket.send_to(form, everywhere));
            }
        }
    }
    Ok(())
}

pub fn refused_on_local_network(error: &io::Error) -> bool {
    (cfg!(target_os = "macos") && error.kind() == io::ErrorKind::HostUnreachable)
        || (cfg!(target_os = "android") && error.kind() == io::ErrorKind::PermissionDenied)
}

const PLAIN: usize = 6 + 16 * 6;
const PASSWORD: usize = 6;

fn magic_packet(sleeper: Hardware) -> [u8; PLAIN + PASSWORD] {
    let mut packet = [0; PLAIN + PASSWORD];
    packet[..6].fill(0xff);
    for copy in packet[6..PLAIN].as_chunks_mut::<6>().0 {
        *copy = sleeper;
    }
    packet
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn hardware(text: &str, separator: char) -> Option<Hardware> {
    let mut hardware = [0; 6];
    let mut parts = text.trim().split(separator);
    for byte in &mut hardware {
        *byte = u8::from_str_radix(parts.next()?, 16).ok()?;
    }
    (parts.next().is_none() && hardware != [0; 6]).then_some(hardware)
}
