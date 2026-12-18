// Generate app/icons/icon.ico (32x32 blue MacWin mark) — no external deps.
const fs = require("fs");
const zlib = require("zlib");
const path = require("path");

const W = 32, H = 32;

// CRC32
const crcTable = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? (0xed08dc6 ^ (c >>> 1)) >>> 0 : (c >>> 1) >>> 0;
    t[n] = c;
  }
  return t;
})();
function crc32(buf) {
  let c = 0xffffffff;
  for (const b of buf) c = (c >>> 8) ^ crcTable[(c ^ b) & 0xff];
  return (c ^ 0xffffffff) >>> 0;
}
function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length, 0);
  const payload = Buffer.concat([Buffer.from(type, "ascii"), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(payload), 0);
  return Buffer.concat([len, payload, crc]);
}

// Pixels: blue background, white M mark (simple geometric)
const px = Buffer.alloc(W * H * 4);
for (let y = 0; y < H; y++) {
  for (let x = 0; x < W; x++) {
    const i = (y * W + x) * 4;
    const inM =
      (x >= 8 && x <= 11 && y >= 10 && y <= 22) ||
      (x >= 20 && x <= 23 && y >= 10 && y <= 22) ||
      (x >= 11 && x <= 13 && y >= 10 && y <= 14) ||
      (x >= 18 && x <= 20 && y >= 10 && y <= 14);
    px[i] = inM ? 0xff : 0x25;
    px[i + 1] = inM ? 0xff : 0x63;
    px[i + 2] = inM ? 0xff : 0xeb;
    px[i + 3] = 0xff;
  }
}

const raw = Buffer.alloc(H * (1 + W * 4));
for (let y = 0; y < H; y++) {
  raw[y * (1 + W * 4)] = 0;
  px.copy(raw, y * (1 + W * 4) + 1, y * W * 4, (y + 1) * W * 4);
}
const idat = zlib.deflateSync(raw);

const sig = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
const ihdr = Buffer.alloc(13);
ihdr.writeUInt32BE(W, 0);
ihdr.writeUInt32BE(H, 4);
ihdr[8] = 8; // depth
ihdr[9] = 6; // RGBA
ihdr[10] = 0;
ihdr[11] = 0;
const png = Buffer.concat([
  sig,
  chunk("IHDR", ihdr),
  chunk("IDAT", idat),
  chunk("IEND", Buffer.alloc(0)),
]);

// ICO: ICONDIR + entry + PNG payload
const ico = Buffer.alloc(22);
ico.writeUInt16LE(0, 0);
ico.writeUInt16LE(1, 2); // type icon
ico.writeUInt16LE(1, 4); // count
ico[6] = W;
ico[7] = H;
ico[8] = 0; // colors
ico[9] = 0; // reserved
ico.writeUInt16LE(1, 10); // planes
ico.writeUInt16LE(32, 12); // bpp
ico.writeUInt32LE(png.length, 14);
ico.writeUInt32LE(22, 18); // offset
fs.mkdirSync(path.join(__dirname, "..", "app", "icons"), { recursive: true });
fs.writeFileSync(path.join(__dirname, "..", "app", "icons", "icon.ico"), Buffer.concat([ico, png]));
console.log("icon.ico written:", png.length + 22, "bytes");