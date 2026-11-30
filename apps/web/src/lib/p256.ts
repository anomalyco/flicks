// P-256 points: Flicks sends public keys SEC1-compressed (33 bytes); WebCrypto imports and exports
// them uncompressed (65 bytes, 0x04 ‖ x ‖ y), so convert both ways.

const P = 0xffffffff00000001000000000000000000000000ffffffffffffffffffffffffn;
const B = 0x5ac635d8aa3a93e7b3ebbd55769886bc651d06b0cc53b0f63bce3c3e27d2604bn;

function pow(base: bigint, exp: bigint): bigint {
  let result = 1n;
  base %= P;
  while (exp > 0n) {
    if (exp & 1n) result = (result * base) % P;
    base = (base * base) % P;
    exp >>= 1n;
  }
  return result;
}

const toBig = (bytes: Uint8Array) => bytes.reduce((n, b) => (n << 8n) | BigInt(b), 0n);

function toBytes(n: bigint): Uint8Array {
  const out = new Uint8Array(32);
  for (let i = 31; i >= 0; i--) {
    out[i] = Number(n & 0xffn);
    n >>= 8n;
  }
  return out;
}

export function compress(raw: Uint8Array): Uint8Array {
  if (raw.length !== 65 || raw[0] !== 0x04) throw new Error("the browser's key is malformed");
  const out = new Uint8Array(33);
  out[0] = 0x02 | ((raw[64] ?? 0) & 1);
  out.set(raw.subarray(1, 33), 1);
  return out;
}

/** The uncompressed point, or `null` if `key` isn't a compressed P-256 point. */
export function decompress(key: Uint8Array): Uint8Array | null {
  const prefix = key[0];
  if (key.length !== 33 || (prefix !== 0x02 && prefix !== 0x03)) return null;
  const x = toBig(key.subarray(1));
  if (x >= P) return null;
  const rhs = (pow(x, 3n) - 3n * x + B + 3n * P) % P;
  let y = pow(rhs, (P + 1n) / 4n);
  if ((y * y) % P !== rhs) return null;
  if (Number(y & 1n) !== (prefix & 1)) y = P - y;
  const out = new Uint8Array(65);
  out[0] = 0x04;
  out.set(key.subarray(1), 1);
  out.set(toBytes(y), 33);
  return out;
}

export async function importPublic(key: Uint8Array): Promise<CryptoKey | null> {
  const raw = decompress(key);
  if (!raw) return null;
  try {
    return await crypto.subtle.importKey('raw', raw as BufferSource, { name: 'ECDSA', namedCurve: 'P-256' }, false, ['verify']);
  } catch {
    return null;
  }
}

/** Checks a 64-byte `r ‖ s` ECDSA P-256 SHA-256 signature, as flicks_client::keys::verify does. */
export async function verify(key: Uint8Array, message: Uint8Array, signature: Uint8Array): Promise<boolean> {
  const imported = await importPublic(key);
  if (!imported || signature.length !== 64) return false;
  return crypto.subtle.verify({ name: 'ECDSA', hash: 'SHA-256' }, imported, signature as BufferSource, message as BufferSource);
}
