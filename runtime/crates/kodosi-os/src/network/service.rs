#![allow(unsafe_code)]

use std::{io, net::UdpSocket, os::fd::AsRawFd as _};

use nix::libc::{SOL_SOCKET, c_int, c_void, setsockopt, socklen_t};

const SO_NET_SERVICE_TYPE: c_int = 0x1116;
const NET_SERVICE_TYPE_RV: c_int = 5;

pub fn carry_as_screen_sharing(socket: &UdpSocket) -> io::Result<()> {
    let class = NET_SERVICE_TYPE_RV;
    let result = unsafe {
        setsockopt(
            socket.as_raw_fd(),
            SOL_SOCKET,
            SO_NET_SERVICE_TYPE,
            (&raw const class).cast::<c_void>(),
            socklen_t::try_from(size_of::<c_int>()).map_err(io::Error::other)?,
        )
    };
    (result == 0).ok_or_else(io::Error::last_os_error)
}
