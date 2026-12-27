// A QR code for an address, drawn in the app (Settings → Other devices): no
// network and no library. Byte mode, error correction M (it still reads with
// about 15 % of it smudged or under a glare), versions 1 to 10 (213 bytes at
// most, longer than any address Lumo shows), the mask with the lowest penalty
// (ISO/IEC 18004 §7.8.3). Mantissa draws its own the same way (serve/web/qr.js).

type Grid = number[][];

/** By version: the error-correction codewords of a block, then [blocks, data codewords] of its one or two groups. */
const BLOCKS: [number, ...[number, number][]][] = [
  [10, [1, 16]], [16, [1, 28]], [26, [1, 44]], [18, [2, 32]], [24, [2, 43]], [16, [4, 27]],
  [18, [4, 31]], [22, [2, 38], [2, 39]], [22, [3, 36], [2, 37]], [26, [4, 43], [1, 44]],
];
const ALIGN = [[], [6, 18], [6, 22], [6, 26], [6, 30], [6, 34], [6, 22, 38], [6, 24, 42], [6, 26, 46], [6, 28, 50]];
const MAX_VERSION = BLOCKS.length;

const groupsOf = (v: number) => BLOCKS[v - 1].slice(1) as [number, number][];
const dataCodewords = (v: number) => groupsOf(v).reduce((n, [blocks, len]) => n + blocks * len, 0);
const countBits = (v: number) => (v < 10 ? 8 : 16);

// ── Reed-Solomon, over GF(256) ────────────────────────────────────────────────

const EXP = new Uint8Array(512);
const LOG = new Uint8Array(256);
for (let i = 0, x = 1; i < 255; i++, x = (x << 1) ^ (x & 0x80 ? 0x11d : 0)) {
  EXP[i] = x;
  LOG[x] = i;
}
for (let i = 255; i < 512; i++) EXP[i] = EXP[i - 255];
const mul = (a: number, b: number) => (a && b ? EXP[LOG[a] + LOG[b]] : 0);

function correction(data: number[], n: number): number[] {
  let g = [1];
  for (let i = 0; i < n; i++) {
    const next = new Array<number>(g.length + 1).fill(0);
    g.forEach((c, j) => {
      next[j] ^= c;
      next[j + 1] ^= mul(c, EXP[i]);
    });
    g = next;
  }
  const r = new Array<number>(n).fill(0);
  for (const d of data) {
    const f = d ^ r.shift()!;
    r.push(0);
    for (let i = 0; i < n; i++) r[i] ^= mul(g[i + 1], f);
  }
  return r;
}

/** The message: mode, length, bytes and padding, split in blocks, each with its correction, interleaved. */
function codewords(bytes: Uint8Array, v: number): number[] {
  const bits: number[] = [];
  const put = (x: number, n: number) => {
    for (let i = n - 1; i >= 0; i--) bits.push((x >>> i) & 1);
  };
  put(4, 4);
  put(bytes.length, countBits(v));
  bytes.forEach((b) => put(b, 8));
  const room = dataCodewords(v) * 8;
  put(0, Math.min(4, room - bits.length));
  while (bits.length % 8) bits.push(0);
  const data: number[] = [];
  for (let i = 0; i < bits.length; i += 8) data.push(bits.slice(i, i + 8).reduce((a, b) => (a << 1) | b, 0));
  for (let p = 0; data.length < room / 8; p ^= 1) data.push(p ? 0x11 : 0xec);
  const blocks: number[][] = [];
  let at = 0;
  for (const [n, len] of groupsOf(v)) {
    for (let i = 0; i < n; i++) {
      blocks.push(data.slice(at, at + len));
      at += len;
    }
  }
  const out: number[] = [];
  const longest = Math.max(...blocks.map((b) => b.length));
  for (let i = 0; i < longest; i++) for (const b of blocks) if (i < b.length) out.push(b[i]);
  const size = BLOCKS[v - 1][0];
  const extra = blocks.map((b) => correction(b, size));
  for (let i = 0; i < size; i++) for (const e of extra) out.push(e[i]);
  return out;
}

// ── The modules ───────────────────────────────────────────────────────────────

/** The fixed patterns; `fixed` marks what the data goes around. */
function base(v: number): { m: Grid; fixed: boolean[][] } {
  const n = v * 4 + 17;
  const m: Grid = Array.from({ length: n }, () => new Array<number>(n).fill(0));
  const fixed = m.map((r) => r.map(() => false));
  const set = (x: number, y: number, dark: boolean) => {
    m[y][x] = dark ? 1 : 0;
    fixed[y][x] = true;
  };
  for (const [cx, cy] of [[3, 3], [n - 4, 3], [3, n - 4]]) {
    for (let dy = -4; dy <= 4; dy++) {
      for (let dx = -4; dx <= 4; dx++) {
        const x = cx + dx;
        const y = cy + dy;
        const d = Math.max(Math.abs(dx), Math.abs(dy));
        if (x >= 0 && x < n && y >= 0 && y < n) set(x, y, d !== 2 && d !== 4);
      }
    }
  }
  for (let i = 8; i < n - 8; i++) {
    set(6, i, i % 2 === 0);
    set(i, 6, i % 2 === 0);
  }
  const marks = ALIGN[v - 1];
  const last = marks[marks.length - 1];
  for (const ay of marks) {
    for (const ax of marks) {
      // The corners with a finder pattern have none.
      if ((ax === 6 && (ay === 6 || ay === last)) || (ax === last && ay === 6)) continue;
      for (let dy = -2; dy <= 2; dy++) for (let dx = -2; dx <= 2; dx++) set(ax + dx, ay + dy, Math.max(Math.abs(dx), Math.abs(dy)) !== 1);
    }
  }
  format(m, 0, fixed);
  if (v >= 7) {
    let r = v;
    for (let i = 0; i < 12; i++) r = (r << 1) ^ ((r >>> 11) & 1 ? 0x1f25 : 0);
    const bits = (v << 12) | r;
    for (let i = 0; i < 18; i++) {
      const dark = ((bits >>> i) & 1) === 1;
      const a = n - 11 + (i % 3);
      const b = Math.floor(i / 3);
      set(a, b, dark);
      set(b, a, dark);
    }
  }
  set(8, n - 8, true);
  return { m, fixed };
}

/** The format (correction M, which is 00, and the mask), written twice; `fixed` given, its place is taken too. */
function format(m: Grid, mask: number, fixed?: boolean[][]) {
  const n = m.length;
  let r = mask;
  for (let i = 0; i < 10; i++) r = (r << 1) ^ ((r >>> 9) & 1 ? 0x537 : 0);
  const bits = ((mask << 10) | r) ^ 0x5412;
  const put = (x: number, y: number, i: number) => {
    m[y][x] = (bits >>> i) & 1;
    if (fixed) fixed[y][x] = true;
  };
  for (let i = 0; i <= 5; i++) put(8, i, i);
  put(8, 7, 6);
  put(8, 8, 7);
  put(7, 8, 8);
  for (let i = 9; i < 15; i++) put(14 - i, 8, i);
  for (let i = 0; i < 8; i++) put(n - 1 - i, 8, i);
  for (let i = 8; i < 15; i++) put(8, n - 15 + i, i);
}

const MASKS: ((x: number, y: number) => boolean)[] = [
  (x, y) => (x + y) % 2 === 0, (_, y) => y % 2 === 0, (x) => x % 3 === 0, (x, y) => (x + y) % 3 === 0,
  (x, y) => (Math.floor(y / 2) + Math.floor(x / 3)) % 2 === 0, (x, y) => ((x * y) % 2) + ((x * y) % 3) === 0,
  (x, y) => (((x * y) % 2) + ((x * y) % 3)) % 2 === 0, (x, y) => (((x + y) % 2) + ((x * y) % 3)) % 2 === 0,
];

/** The codewords' bits, two columns at a time from the bottom right, up then down, around the patterns. */
function place(m: Grid, fixed: boolean[][], words: number[], mask: (x: number, y: number) => boolean) {
  const n = m.length;
  let i = 0;
  for (let right = n - 1; right >= 1; right -= 2) {
    if (right === 6) right = 5;
    for (let k = 0; k < n; k++) {
      const y = ((right + 1) & 2) === 0 ? n - 1 - k : k;
      for (let j = 0; j < 2; j++) {
        const x = right - j;
        if (fixed[y][x]) continue;
        const bit = i < words.length * 8 ? (words[i >>> 3] >>> (7 - (i & 7))) & 1 : 0;
        m[y][x] = mask(x, y) ? bit ^ 1 : bit;
        i++;
      }
    }
  }
}

function penalty(m: Grid): number {
  const n = m.length;
  let p = 0;
  const lines = (at: (a: number, b: number) => number) => {
    for (let a = 0; a < n; a++) {
      let run = 1;
      let row = String(at(a, 0));
      for (let b = 1; b <= n; b++) {
        if (b < n) row += at(a, b);
        if (b < n && at(a, b) === at(a, b - 1)) run++;
        else {
          if (run >= 5) p += run - 2;
          run = 1;
        }
      }
      // A finder's 1:1:3:1:1, with four light modules on one side.
      for (let b = 0; b + 11 <= n; b++) if (row.startsWith("10111010000", b) || row.startsWith("00001011101", b)) p += 40;
    }
  };
  lines((a, b) => m[a][b]);
  lines((a, b) => m[b][a]);
  let dark = 0;
  for (let y = 0; y < n; y++) {
    for (let x = 0; x < n; x++) {
      dark += m[y][x];
      if (y < n - 1 && x < n - 1 && m[y][x] === m[y][x + 1] && m[y][x] === m[y + 1][x] && m[y][x] === m[y + 1][x + 1]) p += 3;
    }
  }
  return p + Math.floor(Math.abs(dark * 20 - n * n * 10) / (n * n)) * 10;
}

/** The code's modules (1 is dark), without the light border it needs around; null for a text too long. */
export function qrModules(text: string): Grid | null {
  const bytes = new TextEncoder().encode(text);
  let v = 1;
  while (v <= MAX_VERSION && 4 + countBits(v) + bytes.length * 8 > dataCodewords(v) * 8) v++;
  if (v > MAX_VERSION) return null;
  const words = codewords(bytes, v);
  let best: Grid | null = null;
  let least = Infinity;
  MASKS.forEach((mask, k) => {
    const { m, fixed } = base(v);
    place(m, fixed, words, mask);
    format(m, k);
    const p = penalty(m);
    if (p < least) {
      least = p;
      best = m;
    }
  });
  return best;
}

/** The light modules a camera needs around the code. */
export const QR_QUIET = 4;

/** The dark modules as one SVG path, inside its light border. */
export function qrPath(modules: Grid): string {
  return modules.map((row, y) => row.map((dark, x) => (dark ? `M${x + QR_QUIET} ${y + QR_QUIET}h1v1h-1z` : "")).join("")).join("");
}
