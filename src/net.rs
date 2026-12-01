//! Minimal UDP messaging: send/receive serde messages over a non-blocking
//! socket, with optional simulated latency and packet loss for testing.

use serde::{de::DeserializeOwned, Serialize};
use std::collections::VecDeque;
use std::io;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

/// Simulated network conditions applied to outgoing packets.
#[derive(Debug, Clone, Copy, Default)]
pub struct NetSim {
    pub latency_ms: f32,
    pub jitter_ms: f32,
    /// 0..1 chance a packet is dropped.
    pub loss: f32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct NetStats {
    pub packets_sent: u64,
    pub packets_received: u64,
    pub bytes_sent: u64,
    pub bytes_received: u64,
}

pub struct NetSocket {
    socket: UdpSocket,
    protocol_id: u32,
    pub sim: NetSim,
    pub stats: NetStats,
    delayed: VecDeque<(Instant, SocketAddr, Vec<u8>)>,
    rng: u32,
    buf: Vec<u8>,
}

impl NetSocket {
    /// Bind a non-blocking socket. Packets not starting with `protocol_id`
    /// are ignored.
    pub fn bind(addr: impl ToSocketAddrs, protocol_id: u32) -> io::Result<Self> {
        let socket = UdpSocket::bind(addr)?;
        socket.set_nonblocking(true)?;
        Ok(Self {
            socket,
            protocol_id,
            sim: NetSim::default(),
            stats: NetStats::default(),
            delayed: VecDeque::new(),
            rng: 0x9E37_79B9,
            buf: vec![0; 65536],
        })
    }

    /// Allow sending to broadcast addresses (LAN server discovery).
    pub fn set_broadcast(&self, on: bool) -> io::Result<()> {
        self.socket.set_broadcast(on)
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        self.rng as f32 / u32::MAX as f32
    }

    pub fn send<T: Serialize>(&mut self, to: SocketAddr, msg: &T) -> io::Result<()> {
        let mut data = self.protocol_id.to_le_bytes().to_vec();
        bincode::serialize_into(&mut data, msg).map_err(io::Error::other)?;
        self.stats.packets_sent += 1;
        self.stats.bytes_sent += data.len() as u64;
        if self.sim.loss > 0.0 && self.rand() < self.sim.loss {
            return Ok(());
        }
        if self.sim.latency_ms > 0.0 || self.sim.jitter_ms > 0.0 {
            let ms = (self.sim.latency_ms + self.sim.jitter_ms * (self.rand() * 2.0 - 1.0)).max(0.0);
            self.delayed.push_back((Instant::now() + Duration::from_secs_f32(ms / 1000.0), to, data));
            return Ok(());
        }
        self.send_raw(to, &data)
    }

    fn send_raw(&self, to: SocketAddr, data: &[u8]) -> io::Result<()> {
        match self.socket.send_to(data, to) {
            Ok(_) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(()),
            // ICMP "port unreachable" from a peer that went away.
            Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Send any simulated-latency packets that are due.
    pub fn flush(&mut self) {
        let now = Instant::now();
        let mut i = 0;
        while i < self.delayed.len() {
            if self.delayed[i].0 <= now {
                let (_, to, data) = self.delayed.remove(i).unwrap();
                let _ = self.send_raw(to, &data);
            } else {
                i += 1;
            }
        }
    }

    /// Receive the next valid message, if any.
    pub fn recv<T: DeserializeOwned>(&mut self) -> Option<(SocketAddr, T)> {
        self.flush();
        loop {
            match self.socket.recv_from(&mut self.buf) {
                Ok((len, from)) => {
                    if len < 4 || self.buf[..4] != self.protocol_id.to_le_bytes() {
                        continue;
                    }
                    self.stats.packets_received += 1;
                    self.stats.bytes_received += len as u64;
                    if let Ok(msg) = bincode::deserialize(&self.buf[4..len]) {
                        return Some((from, msg));
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return None,
                Err(e) if e.kind() == io::ErrorKind::ConnectionRefused || e.kind() == io::ErrorKind::ConnectionReset => {
                    continue
                }
                Err(_) => return None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_over_localhost() {
        let mut a = NetSocket::bind("127.0.0.1:0", 7).unwrap();
        let mut b = NetSocket::bind("127.0.0.1:0", 7).unwrap();
        let mut other = NetSocket::bind("127.0.0.1:0", 8).unwrap();
        let b_addr = b.local_addr().unwrap();
        other.send(b_addr, &(9u32, "wrong protocol".to_string())).unwrap();
        a.send(b_addr, &(1u32, "hello".to_string())).unwrap();
        let mut got = None;
        for _ in 0..100 {
            if let Some((_, m)) = b.recv::<(u32, String)>() {
                got = Some(m);
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(got, Some((1, "hello".to_string())));
    }
}
