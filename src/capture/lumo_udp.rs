// LUM1 receiver for one trusted sender IP. Pass only datagrams from that IP.
// Call expire on socket timeout. All timestamps come from the receiver clock.
use std::time::{Duration, Instant};

const DEADLINE: Duration = Duration::from_millis(30);
const SESSION_IDLE: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, PartialEq)]
struct Header {
    session: u32,
    seq: u32,
    w: usize,
    h: usize,
    n: usize,
    fec: bool,
}

impl Header {
    fn parse(p: &[u8]) -> Option<(Self, usize)> {
        if p.len() < 24 || &p[..4] != b"LUM1" || p[20] > 1 || p[21..24] != [0; 3] {
            return None;
        }
        let word = |i| u16::from_be_bytes([p[i], p[i + 1]]) as usize;
        let (w, h, n, i) = (word(12), word(14), word(16), word(18));
        let fec = p[20] == 1;
        if !(64..=960).contains(&w) || !(36..=540).contains(&h) || (w | h) & 1 != 0 {
            return None;
        }
        let blocks = w * h / 4;
        if n != blocks.div_ceil(204)
            || i >= n + usize::from(fec)
            || p.len() != 24 + 6 * blocks.div_ceil(n)
        {
            return None;
        }
        Some((
            Self {
                session: u32::from_be_bytes(p[4..8].try_into().ok()?),
                seq: u32::from_be_bytes(p[8..12].try_into().ok()?),
                w,
                h,
                n,
                fec,
            },
            i,
        ))
    }
}

pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub nv12: Vec<u8>,
    pub recovered: bool,
    pub interpolated_blocks: usize,
}

struct Pending {
    header: Header,
    deadline: Instant,
    packets: Vec<Option<Vec<u8>>>,
    missing: usize,
}

impl Pending {
    fn new(header: Header, now: Instant) -> Self {
        Self {
            header,
            deadline: now + DEADLINE,
            packets: vec![None; header.n + 1],
            missing: header.n,
        }
    }

    fn finish(mut self, previous: Option<&Frame>) -> Option<Frame> {
        let Header { w, h, n, .. } = self.header;
        let mut recovered = false;
        if self.missing == 1
            && let Some(mut xor) = self.packets[n].take()
        {
            for packet in self.packets.iter().flatten() {
                for (a, b) in xor.iter_mut().zip(packet) {
                    *a ^= b;
                }
            }
            let slot = self.packets[..n].iter_mut().find(|p| p.is_none())?;
            *slot = Some(xor);
            recovered = true;
            self.missing = 0;
        }
        if self.missing * 5 > n {
            return None;
        }
        let mut image = vec![0; w * h * 3 / 2];
        let cols = w / 2;
        let mut holes = Vec::new();
        for k in 0..w * h / 4 {
            let row = k / cols;
            let col = (k + 7 * row) % cols;
            let indices = offsets(w, h, row, col);
            if let Some(data) = &self.packets[k % n] {
                let b = k / n * 6;
                for (j, dst) in indices.into_iter().enumerate() {
                    image[dst] = data[b + j];
                }
            } else {
                holes.push((row, col));
            }
        }
        let prev = previous.filter(|f| f.width == w && f.height == h && f.interpolated_blocks == 0);
        for &(r, c) in &holes {
            let mut sum = [0usize; 6];
            let mut count = 0;
            let mut stable = prev.is_some();
            for (y, x) in [
                (r.wrapping_sub(1), c),
                (r + 1, c),
                (r, c.wrapping_sub(1)),
                (r, c + 1),
            ] {
                if y >= h / 2 || x >= cols {
                    continue;
                }
                let k = y * cols + (x + cols - (7 * y) % cols) % cols;
                if self.packets[k % n].is_none() {
                    continue;
                }
                for (j, src) in offsets(w, h, y, x).into_iter().enumerate() {
                    sum[j] += image[src] as usize;
                    if let Some(f) = prev
                        && image[src].abs_diff(f.nv12[src]) > 8
                    {
                        stable = false;
                    }
                }
                count += 1;
            }
            for (j, dst) in offsets(w, h, r, c).into_iter().enumerate() {
                image[dst] = if stable && let Some(f) = prev {
                    f.nv12[dst]
                } else {
                    (sum[j] + count / 2).checked_div(count)? as u8
                };
            }
        }
        Some(Frame {
            width: w,
            height: h,
            nv12: image,
            recovered,
            interpolated_blocks: holes.len(),
        })
    }
}

fn offsets(w: usize, h: usize, row: usize, col: usize) -> [usize; 6] {
    let y = 2 * (row * w + col);
    let uv = w * h + row * w + 2 * col;
    [y, y + 1, y + w, y + w + 1, uv, uv + 1]
}

#[derive(Default)]
pub struct Decoder {
    last: Option<(Header, Instant)>,
    pending: Option<Pending>,
    previous: Option<Frame>,
}

impl Decoder {
    fn flush(&mut self, now: Instant) -> Option<&Frame> {
        let pending = self.pending.take()?;
        let prev = self.previous.as_ref().filter(|_| {
            self.last
                .is_some_and(|(_, t)| now.duration_since(t) < SESSION_IDLE)
        });
        self.previous = pending.finish(prev);
        self.previous.as_ref()
    }

    pub fn expire(&mut self, now: Instant) -> Option<&Frame> {
        if self.pending.as_ref()?.deadline <= now {
            self.flush(now)
        } else {
            None
        }
    }

    pub fn push(&mut self, packet: &[u8], now: Instant) -> Option<&Frame> {
        let (header, i) = Header::parse(packet)?;
        let mut new_frame = true;
        if let Some((last, t)) = self.last {
            if header.session != last.session {
                if now.duration_since(t) < SESSION_IDLE {
                    return None;
                }
                self.pending = None;
                self.previous = None;
            } else {
                let delta = header.seq.wrapping_sub(last.seq);
                if delta >= 0x8000_0000 {
                    return None;
                }
                if delta == 0 {
                    if header != last || self.pending.is_none() {
                        return None;
                    }
                    new_frame = false;
                } else if delta != 1 || now.duration_since(t) >= SESSION_IDLE {
                    self.previous = None;
                }
            }
        }
        let mut emitted = false;
        if new_frame {
            if self.pending.is_some() {
                emitted = self.flush(now).is_some();
            }
            self.pending = Some(Pending::new(header, now));
            self.last = Some((header, now));
        }
        let pending = self.pending.as_mut()?;
        if now >= pending.deadline {
            return self.flush(now);
        }
        if pending.packets[i].is_some() {
            return None;
        }
        pending.packets[i] = Some(packet[24..].to_vec());
        if i < header.n {
            pending.missing -= 1;
        }
        if pending.missing == 0 || (pending.missing == 1 && pending.packets[header.n].is_some()) {
            return self.flush(now);
        }
        if emitted {
            self.previous.as_ref()
        } else {
            None
        }
    }
}

use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, UdpSocket};

// Incoming packets wake recv_from immediately. Poll cancellation less often
// after the session goes idle, keeping the repair deadline precise during playback.
const WAIT_FOR_FRAME: Duration = Duration::from_millis(100);
const WAIT_FOR_PACKET: Duration = Duration::from_millis(5);

pub struct Receiver {
    streaming: bool,
    socket: UdpSocket,
    tv: IpAddr,
    decoder: Decoder,
}

impl Receiver {
    #[cfg(test)]
    pub fn local_port(&self) -> io::Result<u16> {
        Ok(self.socket.local_addr()?.port())
    }
    pub fn bind(tv: Ipv4Addr, port: u16) -> io::Result<Self> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port))?;
        socket.set_read_timeout(Some(WAIT_FOR_FRAME))?;
        Ok(Self {
            streaming: false,
            socket,
            tv: tv.into(),
            decoder: Decoder::default(),
        })
    }

    // One bounded receive step. Poll cancellation before each call and continue
    // on None. A larger buffer allows rejection of oversized datagrams.
    pub fn step(&mut self) -> io::Result<Option<&Frame>> {
        let streaming = self.decoder.pending.is_some()
            || self
                .decoder
                .last
                .is_some_and(|(_, time)| time.elapsed() < SESSION_IDLE);
        if self.streaming != streaming {
            self.socket.set_read_timeout(Some(if streaming {
                WAIT_FOR_PACKET
            } else {
                WAIT_FOR_FRAME
            }))?;
            self.streaming = streaming;
        }
        let mut buf = [0; 2048];
        match self.socket.recv_from(&mut buf) {
            Ok((n, peer)) if peer.ip() == self.tv => {
                let now = Instant::now();
                // Expire even if unrelated, duplicate or invalid traffic keeps arriving.
                if self
                    .decoder
                    .pending
                    .as_ref()
                    .is_some_and(|p| p.deadline <= now)
                {
                    let emitted = self.decoder.flush(now).is_some();
                    self.decoder.push(&buf[..n], now);
                    return Ok(if emitted {
                        self.decoder.previous.as_ref()
                    } else {
                        None
                    });
                }
                Ok(self.decoder.push(&buf[..n], now))
            }
            Ok(_) => Ok(self.decoder.expire(Instant::now())),
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) =>
            {
                Ok(self.decoder.expire(Instant::now()))
            }
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests;
