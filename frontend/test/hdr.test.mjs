import assert from "node:assert/strict";
import test from "node:test";
import { crc32, inflateSync } from "node:zlib";
import { hdrPng } from "../../src/web/hdr.mjs";

function decode(color, gain) {
  const png = Buffer.from(hdrPng(color, gain).split(",")[1], "base64");
  assert.equal(png.subarray(0, 8).toString("hex"), "89504e470d0a1a0a");
  const chunks = {};
  for (let i = 8; i < png.length;) {
    const end = i + 8 + png.readUInt32BE(i);
    const name = png.toString("ascii", i + 4, i + 8);
    assert.equal(crc32(png.subarray(i + 4, end)), png.readUInt32BE(end), name);
    chunks[name] = png.subarray(i + 8, end);
    i = end + 4;
  }
  assert.deepEqual(Object.keys(chunks), ["IHDR", "cICP", "IDAT", "IEND"]);
  assert.equal(chunks.IHDR.toString("hex"), "00000001000000011002000000");
  assert.equal(chunks.cICP.toString("hex"), "09100001");
  const row = inflateSync(chunks.IDAT);
  assert.equal(row.length, 7);
  assert.equal(row[0], 0);
  return [1, 3, 5].map(offset => {
    const v = (row.readUInt16BE(offset) / 65535) ** (1 / 78.84375);
    return 10000 * (Math.max(0, v - 0.8359375) / (18.8515625 - 18.6875 * v)) ** (1 / 0.1593017578125);
  });
}

test("HDR PNG encodes absolute PQ luminance and keeps black at zero", () => {
  assert.deepEqual(decode("#000000", 4), [0, 0, 0]);
  for (const gain of [1, 2, 3, 4]) {
    for (const nits of decode("#ffffff", gain)) assert.ok(Math.abs(nits - 203 * gain) < 0.1);
  }
  for (const nits of decode("#808080", 1)) assert.ok(Math.abs(nits - 43.82) < 0.02);
});

test("HDR PNG transforms sRGB red to BT.2020 before PQ encoding", () => {
  const red = decode("#ff0000", 1);
  [127.36, 14.03, 3.33].forEach((value, i) => assert.ok(Math.abs(red[i] - value) < 0.02));
});
