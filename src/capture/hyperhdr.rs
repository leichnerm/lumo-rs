// HyperHDR FlatBuffers subset used by tizen-os-ambilight (Register, RawImage and NV12Image).
use std::{
    io::{ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};

use super::Pixels;

// A registered sender can pause between images. Bound incomplete messages separately.
const IDLE_TIMEOUT: Duration = Duration::from_secs(30);
const PACKET_TIMEOUT: Duration = Duration::from_secs(3);

const MAX_WIDTH: u32 = 3840;
const MAX_HEIGHT: u32 = 2160;
// Bound allocations before reading the FlatBuffer, including its tables and metadata.
const MAX_PACKET: usize = (MAX_WIDTH * MAX_HEIGHT * 3) as usize + 4096;

pub(super) struct Receiver {
    listener: TcpListener,
    stream: Option<TcpStream>,
    priority: Option<u32>,
    body: Vec<u8>,
}

impl Receiver {
    pub fn bind() -> Result<Self> {
        Self::new(
            TcpListener::bind("0.0.0.0:19400").context("Cannot open HyperHDR TCP port 19400")?,
        )
    }

    fn new(listener: TcpListener) -> Result<Self> {
        listener.set_nonblocking(true)?;
        Ok(Self {
            listener,
            stream: None,
            priority: None,
            body: Vec::new(),
        })
    }

    pub fn read(
        &mut self,
        mut bgr: Vec<u8>,
        mut poll: impl FnMut() -> bool,
    ) -> Result<Option<Pixels>> {
        while self.stream.is_none() {
            if poll() {
                return Ok(None);
            }
            match self.listener.accept() {
                Ok((stream, std::net::SocketAddr::V4(addr)))
                    if addr.ip().is_loopback() || addr.ip().is_private() =>
                {
                    stream.set_nonblocking(false)?;
                    stream.set_read_timeout(Some(Duration::from_millis(100)))?;
                    stream.set_write_timeout(Some(Duration::from_millis(200)))?;
                    self.stream = Some(stream);
                }
                Ok(_) => continue,
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    thread::park_timeout(Duration::from_millis(25))
                }
                Err(e) => return Err(e.into()),
            }
        }
        let stream = self.stream.as_mut().unwrap();
        loop {
            let mut prefix = [0; 4];
            let registered = self.priority.is_some();
            let timeout = if registered {
                IDLE_TIMEOUT
            } else {
                PACKET_TIMEOUT
            };
            receive(
                stream,
                &mut prefix[..1],
                Instant::now() + timeout,
                &mut poll,
                if registered {
                    "No HyperHDR frames for 30 seconds"
                } else {
                    "HyperHDR registration timed out"
                },
            )?;
            let deadline = Instant::now() + PACKET_TIMEOUT;
            receive(
                stream,
                &mut prefix[1..],
                deadline,
                &mut poll,
                "Incomplete HyperHDR packet header",
            )?;
            let len = u32::from_be_bytes(prefix) as usize;
            ensure!(
                (12..=MAX_PACKET).contains(&len),
                "Invalid HyperHDR packet length"
            );
            self.body.resize(len, 0);
            receive(
                stream,
                &mut self.body,
                deadline,
                &mut poll,
                "Incomplete HyperHDR packet body",
            )?;
            match decode(&self.body)
                .context("Expected HyperHDR Register, RGB24 or NV12 up to 3840 × 2160")?
            {
                Request::Register(priority) if self.priority.is_none() => {
                    self.priority = Some(priority);
                    stream.write_all(&reply(priority))?;
                }
                Request::Image {
                    width,
                    height,
                    data,
                } if let Some(priority) = self.priority => {
                    match data {
                        ImageData::Rgb(rgb) => {
                            bgr.clear();
                            bgr.extend_from_slice(rgb);
                            for pixel in bgr.as_chunks_mut::<3>().0 {
                                pixel.swap(0, 2);
                            }
                        }
                        ImageData::Nv12 { y, uv } => {
                            bgr.resize((width * height * 3) as usize, 0);
                            // decode checked even dimensions and both stride × row counts.
                            // OpenCV borrows the planes and writes only the BGR buffer.
                            ensure!(
                                unsafe {
                                    lumo_nv12_bgr(
                                        y.bytes.as_ptr(),
                                        uv.bytes.as_ptr(),
                                        width as i32,
                                        height as i32,
                                        y.stride as i32,
                                        uv.stride as i32,
                                        bgr.as_mut_ptr(),
                                    )
                                },
                                "NV12 conversion failed"
                            );
                        }
                    }
                    stream.write_all(&reply(priority))?;
                    return Ok(Some(Pixels { width, height, bgr }));
                }
                _ => bail!("Expected one HyperHDR registration before images"),
            }
        }
    }
}

// Keep partial TCP reads across timeouts while allowing Off and source changes.
fn receive(
    stream: &mut TcpStream,
    mut dst: &mut [u8],
    deadline: Instant,
    cancelled: &mut impl FnMut() -> bool,
    timeout_error: &str,
) -> Result<()> {
    while !dst.is_empty() {
        ensure!(!cancelled(), "HyperHDR capture stopped");
        ensure!(Instant::now() < deadline, "{timeout_error}");
        match stream.read(dst) {
            Ok(0) => bail!("HyperHDR sender disconnected"),
            Ok(n) => dst = &mut dst[n..],
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

// Length-prefixed Reply with only slot 2 (registered) present.
fn reply(priority: u32) -> [u8; 28] {
    let mut bytes = [
        0, 0, 0, 24, 16, 0, 0, 0, 0, 0, 10, 0, 8, 0, 0, 0, 0, 0, 4, 0, 10, 0, 0, 0, 0, 0, 0, 0,
    ];
    bytes[24..].copy_from_slice(&priority.to_le_bytes());
    bytes
}

enum Request<'a> {
    Register(u32),
    Image {
        width: u32,
        height: u32,
        data: ImageData<'a>,
    },
}

unsafe extern "C" {
    pub(super) fn lumo_nv12_bgr(
        y: *const u8,
        uv: *const u8,
        width: i32,
        height: i32,
        y_stride: i32,
        uv_stride: i32,
        bgr: *mut u8,
    ) -> bool;
}

enum ImageData<'a> {
    Rgb(&'a [u8]),
    Nv12 { y: Plane<'a>, uv: Plane<'a> },
}

struct Plane<'a> {
    bytes: &'a [u8],
    stride: u32,
}

// FlatBuffers offsets are little endian and relative to their own location.
// Follow only the required fields, checking each offset against the bounded packet.
struct Packet<'a>(&'a [u8]);
impl<'a> Packet<'a> {
    fn vector(&self, table: usize, slot: usize, len: u32) -> Option<&'a [u8]> {
        let start = self.target(self.field(table, slot)?)?;
        if self.word(start)? != len {
            return None;
        }
        self.0.get(start + 4..)?.get(..len as usize)
    }

    fn plane(&self, table: usize, slot: usize, width: u32, rows: u32) -> Option<Plane<'a>> {
        let stride = self.word(self.field(table, 4 + slot)?)?;
        if stride < width {
            return None;
        }
        let bytes = self.vector(table, slot, stride.checked_mul(rows)?)?;
        Some(Plane { bytes, stride })
    }

    fn word(&self, pos: usize) -> Option<u32> {
        Some(u32::from_le_bytes(
            self.0.get(pos..)?.first_chunk::<4>()?.to_owned(),
        ))
    }
    fn target(&self, pos: usize) -> Option<usize> {
        let offset = self.word(pos)? as usize;
        (offset >= 4).then_some(())?;
        pos.checked_add(offset)
    }
    fn field(&self, table: usize, slot: usize) -> Option<usize> {
        let vt = table.checked_add_signed(-(self.word(table)? as i32 as i64) as isize)?;
        let header = self.0.get(vt..)?;
        let short =
            |at: usize| Some(u16::from_le_bytes(*header.get(at..)?.first_chunk::<2>()?) as usize);
        let entry = 4 + 2 * slot;
        let offset = short(entry)?;
        (short(0)? >= entry + 2 && offset >= 4 && offset < short(2)?).then_some(table + offset)
    }
}

fn decode(bytes: &[u8]) -> Option<Request<'_>> {
    let p = Packet(bytes);
    let request = p.target(0)?;
    let command = p.target(p.field(request, 1)?)?;
    match *bytes.get(p.field(request, 0)?)? {
        4 => {
            let priority = p.word(p.field(command, 1)?)?;
            (50..=250)
                .contains(&priority)
                .then_some(Request::Register(priority))
        }
        2 => {
            let kind = *bytes.get(p.field(command, 0)?)?;
            let image = p.target(p.field(command, 1)?)?;
            // RawImage starts with one RGB vector, NV12Image with Y and UV.
            let dimension_slot = match kind {
                1 => 1,
                2 => 2,
                _ => return None,
            };
            let width = p.word(p.field(image, dimension_slot)?)?;
            let height = p.word(p.field(image, dimension_slot + 1)?)?;
            if !(1..=MAX_WIDTH).contains(&width) || !(1..=MAX_HEIGHT).contains(&height) {
                return None;
            }
            let data = if kind == 1 {
                ImageData::Rgb(p.vector(image, 0, width * height * 3)?)
            } else {
                if !width.is_multiple_of(2) || !height.is_multiple_of(2) {
                    return None;
                }
                ImageData::Nv12 {
                    y: p.plane(image, 0, width, height)?,
                    uv: p.plane(image, 1, width, height / 2)?,
                }
            };
            Some(Request::Image {
                width,
                height,
                data,
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Independent Python FlatBuffers builder, same slot order as HyperHdrProtocol.cs.
    const REGISTER: &[u8] = &[
        12, 0, 0, 0, 8, 0, 12, 0, 11, 0, 4, 0, 8, 0, 0, 0, 16, 0, 0, 0, 0, 0, 0, 4, 8, 0, 12, 0, 8,
        0, 4, 0, 8, 0, 0, 0, 150, 0, 0, 0, 4, 0, 0, 0, 5, 0, 0, 0, 84, 105, 122, 101, 110, 0, 0, 0,
    ];
    fn image(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = vec![
            12, 0, 0, 0, 8, 0, 12, 0, 11, 0, 4, 0, 8, 0, 0, 0, 16, 0, 0, 0, 0, 0, 0, 2, 8, 0, 10,
            0, 9, 0, 4, 0, 8, 0, 0, 0, 16, 0, 0, 0, 0, 1, 10, 0, 16, 0, 12, 0, 8, 0, 4, 0, 10, 0,
            0, 0, 36, 0, 0, 0, 64, 0, 0, 0, 4, 0, 0, 0, 0, 27, 0, 0,
        ];
        let len = width * height * 3;
        bytes[56..60].copy_from_slice(&height.to_le_bytes());
        bytes[60..64].copy_from_slice(&width.to_le_bytes());
        bytes[68..72].copy_from_slice(&len.to_le_bytes());
        bytes.extend([201, 40, 9].repeat((len / 3) as usize));
        bytes
    }

    // Tizen CreateNv12Packet layout, generated with Python FlatBuffers.
    // Two red pixels and two blue pixels per row. The root shares a vtable.
    const NV12: &[u8] = &[
        4, 0, 0, 0, 244, 255, 255, 255, 16, 0, 0, 0, 0, 0, 0, 2, 8, 0, 12, 0, 11, 0, 4, 0, 8, 0, 0,
        0, 24, 0, 0, 0, 0, 0, 0, 2, 16, 0, 28, 0, 24, 0, 20, 0, 16, 0, 12, 0, 8, 0, 4, 0, 16, 0, 0,
        0, 4, 0, 0, 0, 4, 0, 0, 0, 2, 0, 0, 0, 4, 0, 0, 0, 8, 0, 0, 0, 12, 0, 0, 0, 4, 0, 0, 0, 90,
        240, 240, 110, 8, 0, 0, 0, 82, 82, 41, 41, 82, 82, 41, 41,
    ];

    #[test]
    fn rejects_invalid_nv12_planes() {
        assert!(decode(&NV12[..NV12.len() - 1]).is_none());
        for (offset, value) in [
            (35, 3u32),
            (56, 3),
            (60, 0),
            (60, u32::MAX),
            (64, 1),
            (68, 3),
            (80, 2),
            (88, 7),
        ] {
            let mut invalid = NV12.to_vec();
            invalid[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            assert!(decode(&invalid).is_none(), "offset {offset}");
        }
    }

    #[test]
    fn resumes_after_sender_pause_without_reregistering() -> Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let mut sender = TcpStream::connect(listener.local_addr()?)?;
        sender.set_read_timeout(Some(Duration::from_secs(6)))?;
        let mut receiver = Receiver::new(listener)?;
        let frame = image(64, 36);
        let client = thread::spawn(move || -> Result<()> {
            for (index, packet) in [REGISTER, &frame, &frame].into_iter().enumerate() {
                if index == 2 {
                    thread::sleep(Duration::from_millis(3300));
                }
                sender.write_all(&(packet.len() as u32).to_be_bytes())?;
                sender.write_all(packet)?;
                let mut ack = [0; 28];
                sender.read_exact(&mut ack)?;
                assert_eq!(ack, reply(150));
            }
            Ok(())
        });
        let first = receiver.read(Vec::new(), || false)?.unwrap();
        let second = receiver.read(Vec::new(), || false)?.unwrap();
        assert_eq!(first.bgr, second.bgr);
        client.join().unwrap()?;
        Ok(())
    }

    #[test]
    fn accepts_tizen_and_acknowledges_each_packet() -> Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let mut sender = TcpStream::connect(listener.local_addr()?)?;
        sender.set_read_timeout(Some(Duration::from_secs(2)))?;
        let mut receiver = Receiver::new(listener)?;
        let mut send = |packet: &[u8]| -> Result<()> {
            sender.write_all(&(packet.len() as u32).to_be_bytes())?;
            sender.write_all(packet)?;
            Ok(())
        };
        send(REGISTER)?;
        let widths = [16, 32, 48, 64, 80, 96, 128, 160, 192, 240, 16];
        let mut buffer = Vec::new();
        for width in widths {
            let height = width * 9 / 16;
            send(&image(width, height))?;
            let pixels = receiver.read(buffer, || false)?.unwrap();
            assert_eq!((pixels.width, pixels.height), (width, height));
            assert_eq!(pixels.bgr, [9, 40, 201].repeat((width * height) as usize));
            buffer = pixels.bgr;
            if width == 64 {
                send(NV12)?;
                let pixels = receiver.read(buffer, || false)?.unwrap();
                assert_eq!((pixels.width, pixels.height), (4, 2));
                for row in pixels.bgr.as_chunks::<12>().0 {
                    for (actual, expected) in
                        row.iter().zip([0, 0, 255, 0, 0, 255, 255, 0, 0, 255, 0, 0])
                    {
                        assert!(actual.abs_diff(expected) <= 2);
                    }
                }
                // Independent Y and UV strides. Ignore padding when decoding black and white.
                let mut padded = NV12[..80].to_vec();
                padded[56] = 8;
                padded[60] = 6;
                padded[76] = 16;
                padded.extend([
                    8, 0, 0, 0, 128, 128, 128, 128, 0, 0, 0, 0, 12, 0, 0, 0, 16, 16, 16, 16, 0, 0,
                    235, 235, 235, 235, 0, 0,
                ]);
                send(&padded)?;
                let pixels = receiver.read(pixels.bgr, || false)?.unwrap();
                assert_eq!(&pixels.bgr[..12], &[0; 12]);
                assert_eq!(&pixels.bgr[12..], &[255; 12]);
                buffer = pixels.bgr;
            }
        }
        for _ in 0..=widths.len() + 2 {
            let mut response = [0; 28];
            sender.read_exact(&mut response)?;
            assert_eq!(u32::from_be_bytes(response[..4].try_into()?), 24);
            let p = Packet(&response[4..]);
            assert_eq!(p.word(p.field(p.target(0).unwrap(), 2).unwrap()), Some(150));
        }
        Ok(())
    }

    #[test]
    fn rejects_invalid_priority_dimensions_vector_and_offsets() {
        let mut register = REGISTER.to_vec();
        register[36] = 49;
        assert!(decode(&register).is_none());
        for (w, h) in [(0, 36), (64, 0), (MAX_WIDTH + 1, 1), (1, MAX_HEIGHT + 1)] {
            assert!(decode(&image(w, h)).is_none());
        }
        let bytes = image(64, 36);
        let mut mismatch = bytes.clone();
        mismatch[60] = 63;
        assert!(decode(&mismatch).is_none());
        assert!(decode(&bytes[..bytes.len() - 1]).is_none());
        for pos in [0, 12, 16, 41, 56, 60, 64, 68] {
            let mut invalid = bytes.clone();
            invalid[pos..pos + 4].fill(255);
            assert!(decode(&invalid).is_none());
        }
    }
}
