// One opaque 16-bit pixel. PNG cICP marks full-range BT.2020 RGB with ST 2084 PQ.
// https://www.w3.org/TR/png-3/#11cICP
function chunk(name, data = []) {
  const bytes = new Uint8Array(data.length + 12);
  const view = new DataView(bytes.buffer);
  view.setUint32(0, data.length);
  bytes.set(new TextEncoder().encode(name), 4);
  bytes.set(data, 8);
  let crc = 0xffffffff;
  for (const byte of bytes.subarray(4, -4)) {
    crc ^= byte;
    for (let i = 0; i < 8; i++) crc = (crc >>> 1) ^ ((crc & 1) ? 0xedb88320 : 0);
  }
  view.setUint32(bytes.length - 4, ~crc);
  return bytes;
}

const header = [
  137, 80, 78, 71, 13, 10, 26, 10,
  ...chunk("IHDR", [0, 0, 0, 1, 0, 0, 0, 1, 16, 2, 0, 0, 0]),
  ...chunk("cICP", [9, 16, 0, 1]),
];
const end = chunk("IEND");

function linear(byte) {
  const v = byte / 255;
  return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
}

function pq(nits) {
  const y = (nits / 10000) ** (2610 / 16384);
  const signal = ((3424 + 2413 * 32 * y) / (4096 + 2392 * 32 * y)) ** (2523 / 32);
  return Math.round(signal * 65535);
}

export function hdrPng(hex, gain) {
  const [r, g, b] = [1, 3, 5].map(i => linear(parseInt(hex.slice(i, i + 2), 16)));
  // Linear sRGB to linear BT.2020, with 203 cd/m² reference white at 1×.
  const rgb = [
    0.627404 * r + 0.329283 * g + 0.043313 * b,
    0.069097 * r + 0.919540 * g + 0.011363 * b,
    0.016391 * r + 0.088013 * g + 0.895596 * b,
  ];
  const row = new Uint8Array(7); // filter None followed by three big-endian samples
  const view = new DataView(row.buffer);
  rgb.forEach((value, i) => view.setUint16(1 + i * 2, pq(value * 203 * gain)));

  // A single uncompressed DEFLATE block in a zlib stream, followed by Adler-32.
  let a = 1, sum = 0;
  for (const byte of row) {
    a += byte;
    sum += a;
  }
  const pixels = chunk("IDAT", [0x78, 1, 1, 7, 0, 0xf8, 0xff, ...row, sum >> 8, sum, a >> 8, a]);
  return "data:image/png;base64," + btoa(String.fromCharCode(...header, ...pixels, ...end));
}
