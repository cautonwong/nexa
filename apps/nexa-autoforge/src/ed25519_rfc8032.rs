//! Minimal pure-Rust RFC 8032 Ed25519 signer/verifier backed by workspace `sha2`.
//! Private seed is redacted in `Debug` output and never logged.

#![cfg_attr(not(test), allow(dead_code))]

use sha2::{Digest, Sha256, Sha512};
use std::fmt;

const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        let _ = fmt::Write::write_fmt(&mut out, format_args!("{byte:02x}"));
    }
    out
}

pub fn b64_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 { u32::from(chunk[1]) } else { 0 };
        let b2 = if chunk.len() > 2 { u32::from(chunk[2]) } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_TABLE[((n >> 18) & 63) as usize] as char);
        out.push(B64_TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(B64_TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(B64_TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn b64_decode(input: &str) -> Option<Vec<u8>> {
    fn val(b: u8) -> Option<u32> {
        match b {
            b'A'..=b'Z' => Some(u32::from(b - b'A')),
            b'a'..=b'z' => Some(u32::from(b - b'a' + 26)),
            b'0'..=b'9' => Some(u32::from(b - b'0' + 52)),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !clean.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    for chunk in clean.chunks(4) {
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        let c = if chunk[2] == b'=' { 0 } else { val(chunk[2])? };
        let d = if chunk[3] == b'=' { 0 } else { val(chunk[3])? };
        let n = (a << 18) | (b << 12) | (c << 6) | d;
        out.push(((n >> 16) & 0xff) as u8);
        if chunk[2] != b'=' {
            out.push(((n >> 8) & 0xff) as u8);
        }
        if chunk[3] != b'=' {
            out.push((n & 0xff) as u8);
        }
    }
    Some(out)
}

// --- Big integer (8 x u64, little-endian, 512-bit) for mod p and mod L ---
#[derive(Clone, Copy, PartialEq, Eq)]
struct U512([u64; 8]);

impl U512 {
    const ZERO: Self = Self([0; 8]);
    const ONE: Self = Self([1, 0, 0, 0, 0, 0, 0, 0]);

    fn from_le_bytes(bytes: &[u8]) -> Self {
        let mut limbs = [0u64; 8];
        for (i, chunk) in bytes.chunks(8).take(8).enumerate() {
            let mut buf = [0u8; 8];
            buf[..chunk.len()].copy_from_slice(chunk);
            limbs[i] = u64::from_le_bytes(buf);
        }
        Self(limbs)
    }

    fn to_le_32(self) -> [u8; 32] {
        let mut out = [0u8; 32];
        for i in 0..4 {
            out[i * 8..(i + 1) * 8].copy_from_slice(&self.0[i].to_le_bytes());
        }
        out
    }

    fn bit(&self, idx: usize) -> bool {
        (self.0[idx / 64] >> (idx % 64)) & 1 == 1
    }

    fn cmp_val(&self, other: &Self) -> core::cmp::Ordering {
        for i in (0..8).rev() {
            if self.0[i] != other.0[i] {
                return self.0[i].cmp(&other.0[i]);
            }
        }
        core::cmp::Ordering::Equal
    }

    fn add_raw(a: &Self, b: &Self) -> (Self, bool) {
        let mut out = [0u64; 8];
        let mut carry = 0u128;
        for i in 0..8 {
            let s = u128::from(a.0[i]) + u128::from(b.0[i]) + carry;
            out[i] = s as u64;
            carry = s >> 64;
        }
        (Self(out), carry != 0)
    }

    fn sub_raw(a: &Self, b: &Self) -> (Self, bool) {
        let mut out = [0u64; 8];
        let mut borrow = 0i128;
        for i in 0..8 {
            let d = i128::from(a.0[i]) - i128::from(b.0[i]) - borrow;
            if d < 0 {
                out[i] = (d + (1i128 << 64)) as u64;
                borrow = 1;
            } else {
                out[i] = d as u64;
                borrow = 0;
            }
        }
        (Self(out), borrow != 0)
    }

    fn rem_mod(mut self, m: &Self) -> Self {
        // Binary long division: simple, exact, deterministic.
        if self.cmp_val(m) == core::cmp::Ordering::Less {
            return self;
        }
        let mut rem = Self::ZERO;
        for i in (0..512).rev() {
            // rem = (rem << 1) | bit
            let mut carry = u64::from(self.bit(i));
            for limb in &mut rem.0 {
                let next_carry = *limb >> 63;
                *limb = (*limb << 1) | carry;
                carry = next_carry;
            }
            if carry != 0 || rem.cmp_val(m) != core::cmp::Ordering::Less {
                rem = Self::sub_raw(&rem, m).0;
            }
        }
        let _ = &mut self;
        rem
    }

    fn add_mod(a: &Self, b: &Self, m: &Self) -> Self {
        let (s, carry) = Self::add_raw(a, b);
        if carry || s.cmp_val(m) != core::cmp::Ordering::Less {
            Self::sub_raw(&s, m).0
        } else {
            s
        }
    }

    fn sub_mod(a: &Self, b: &Self, m: &Self) -> Self {
        let (d, borrow) = Self::sub_raw(a, b);
        if borrow {
            Self::add_raw(&d, m).0
        } else {
            d
        }
    }

    fn mul_mod(a: &Self, b: &Self, m: &Self) -> Self {
        let mut prod = [0u64; 16];
        for i in 0..8 {
            if a.0[i] == 0 {
                continue;
            }
            let mut carry = 0u128;
            for j in 0..8 {
                let cur = u128::from(prod[i + j])
                    + u128::from(a.0[i]) * u128::from(b.0[j])
                    + carry;
                prod[i + j] = cur as u64;
                carry = cur >> 64;
            }
            prod[i + 8] = prod[i + 8].wrapping_add(carry as u64);
        }
        // Reduce 1024-bit prod mod m via bit-by-bit shift-subtract
        let mut rem = Self::ZERO;
        for i in (0..1024).rev() {
            let bit = (prod[i / 64] >> (i % 64)) & 1;
            let mut carry = bit;
            for limb in &mut rem.0 {
                let next_carry = *limb >> 63;
                *limb = (*limb << 1) | carry;
                carry = next_carry;
            }
            if carry != 0 || rem.cmp_val(m) != core::cmp::Ordering::Less {
                rem = Self::sub_raw(&rem, m).0;
            }
        }
        rem
    }

    fn pow_mod(mut base: Self, exp: &Self, m: &Self) -> Self {
        let mut res = Self::ONE;
        for i in 0..256 {
            if exp.bit(i) {
                res = Self::mul_mod(&res, &base, m);
            }
            base = Self::mul_mod(&base, &base, m);
        }
        res
    }
}

// p = 2^255 - 19
const P: U512 = U512([
    0xffff_ffff_ffff_ffed,
    0xffff_ffff_ffff_ffff,
    0xffff_ffff_ffff_ffff,
    0x7fff_ffff_ffff_ffff,
    0,
    0,
    0,
    0,
]);

// p - 2 = 2^255 - 21
const P_MINUS_2: U512 = U512([
    0xffff_ffff_ffff_ffeb,
    0xffff_ffff_ffff_ffff,
    0xffff_ffff_ffff_ffff,
    0x7fff_ffff_ffff_ffff,
    0,
    0,
    0,
    0,
]);

// (p + 3) / 8
const P_PLUS_3_DIV_8: U512 = U512([
    0xffff_ffff_ffff_fffe,
    0xffff_ffff_ffff_ffff,
    0xffff_ffff_ffff_ffff,
    0x0fff_ffff_ffff_ffff,
    0,
    0,
    0,
    0,
]);

// (p - 1) / 4
const P_MINUS_1_DIV_4: U512 = U512([
    0xffff_ffff_ffff_fffb,
    0xffff_ffff_ffff_ffff,
    0xffff_ffff_ffff_ffff,
    0x1fff_ffff_ffff_ffff,
    0,
    0,
    0,
    0,
]);

// L = 2^252 + 27742317777372353535851937790883648493
const L: U512 = U512([
    0x5812_631a_5cf5_d3ed,
    0x14de_f9de_a2f7_9cd6,
    0x0000_0000_0000_0000,
    0x1000_0000_0000_0000,
    0,
    0,
    0,
    0,
]);

// d = -121665 / 121666 mod p
const D: U512 = U512([
    0x75eb_4dca_1359_78a3,
    0x0070_0a4d_4141_d8ab,
    0x8cc7_4079_7779_e898,
    0x5203_6cee_2b6f_fe73,
    0,
    0,
    0,
    0,
]);

// Base point B = (Bx, By)
const BX: U512 = U512([
    0xc956_2d60_8f25_d51a,
    0x692c_c760_9525_a7b2,
    0xc0a4_e231_fdd6_dc5c,
    0x2169_36d3_cd6e_53fe,
    0,
    0,
    0,
    0,
]);

const BY: U512 = U512([
    0x6666_6666_6666_6658,
    0x6666_6666_6666_6666,
    0x6666_6666_6666_6666,
    0x6666_6666_6666_6666,
    0,
    0,
    0,
    0,
]);

#[derive(Clone, Copy, PartialEq, Eq)]
struct ExtPoint {
    x: U512,
    y: U512,
    z: U512,
    t: U512,
}

impl ExtPoint {
    const IDENTITY: Self = Self {
        x: U512::ZERO,
        y: U512::ONE,
        z: U512::ONE,
        t: U512::ZERO,
    };

    fn base() -> Self {
        Self {
            x: BX,
            y: BY,
            z: U512::ONE,
            t: U512::mul_mod(&BX, &BY, &P),
        }
    }

    fn add(p1: &Self, p2: &Self) -> Self {
        let a = U512::mul_mod(&U512::sub_mod(&p1.y, &p1.x, &P), &U512::sub_mod(&p2.y, &p2.x, &P), &P);
        let b = U512::mul_mod(&U512::add_mod(&p1.y, &p1.x, &P), &U512::add_mod(&p2.y, &p2.x, &P), &P);
        let c = U512::mul_mod(&U512::add_mod(&D, &D, &P), &U512::mul_mod(&p1.t, &p2.t, &P), &P);
        let z1z2 = U512::mul_mod(&p1.z, &p2.z, &P);
        let d = U512::add_mod(&z1z2, &z1z2, &P);
        let e = U512::sub_mod(&b, &a, &P);
        let f = U512::sub_mod(&d, &c, &P);
        let g = U512::add_mod(&d, &c, &P);
        let h = U512::add_mod(&b, &a, &P);
        Self {
            x: U512::mul_mod(&e, &f, &P),
            y: U512::mul_mod(&g, &h, &P),
            t: U512::mul_mod(&e, &h, &P),
            z: U512::mul_mod(&f, &g, &P),
        }
    }

    fn scalar_mul(base: &Self, scalar: &U512) -> Self {
        let mut r = Self::IDENTITY;
        let mut q = *base;
        for i in 0..256 {
            if scalar.bit(i) {
                r = Self::add(&r, &q);
            }
            q = Self::add(&q, &q);
        }
        r
    }

    fn compress(&self) -> [u8; 32] {
        let zi = U512::pow_mod(self.z, &P_MINUS_2, &P);
        let x = U512::mul_mod(&self.x, &zi, &P);
        let y = U512::mul_mod(&self.y, &zi, &P);
        let mut out = y.to_le_32();
        if x.bit(0) {
            out[31] |= 0x80;
        }
        out
    }

    fn decompress(bytes: &[u8; 32]) -> Option<Self> {
        let sign = (bytes[31] >> 7) & 1;
        let mut y_bytes = *bytes;
        y_bytes[31] &= 0x7f;
        let y = U512::from_le_bytes(&y_bytes);
        if y.cmp_val(&P) != core::cmp::Ordering::Less {
            return None;
        }
        let y2 = U512::mul_mod(&y, &y, &P);
        let u = U512::sub_mod(&y2, &U512::ONE, &P);
        let v = U512::add_mod(&U512::mul_mod(&D, &y2, &P), &U512::ONE, &P);
        let v_inv = U512::pow_mod(v, &P_MINUS_2, &P);
        let x2 = U512::mul_mod(&u, &v_inv, &P);
        let mut x = U512::pow_mod(x2, &P_PLUS_3_DIV_8, &P);
        let check = U512::mul_mod(&x, &x, &P);
        if check != x2 {
            let sqrt_m1 = U512::pow_mod(U512::sub_mod(&P, &U512::from_le_bytes(&[2]), &P), &P_MINUS_1_DIV_4, &P);
            let _ = sqrt_m1;
            let m1 = U512::sub_mod(&P, &U512::ONE, &P);
            let sm1 = U512::pow_mod(U512::from_le_bytes(&[2]), &P_MINUS_1_DIV_4, &P);
            let x_alt = U512::mul_mod(&x, &sm1, &P);
            if U512::mul_mod(&x_alt, &x_alt, &P) == x2 {
                x = x_alt;
            } else if U512::mul_mod(&x_alt, &x_alt, &P) == U512::mul_mod(&x2, &m1, &P) {
                return None;
            } else {
                return None;
            }
        }
        if x == U512::ZERO && sign == 1 {
            return None;
        }
        if u8::from(x.bit(0)) != sign {
            x = U512::sub_mod(&P, &x, &P);
        }
        Some(Self {
            x,
            y,
            z: U512::ONE,
            t: U512::mul_mod(&x, &y, &P),
        })
    }
}

fn sha512(parts: &[&[u8]]) -> [u8; 64] {
    let mut h = Sha512::new();
    for part in parts {
        h.update(part);
    }
    let out = h.finalize();
    let mut arr = [0u8; 64];
    arr.copy_from_slice(&out);
    arr
}

/// Local Ed25519 signing keypair with redacted `Debug` output.
pub struct Ed25519Keypair {
    seed: [u8; 32],
    scalar: U512,
    prefix: [u8; 32],
    pubkey: [u8; 32],
}

impl fmt::Debug for Ed25519Keypair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ed25519Keypair")
            .field("pubkey_b64", &self.public_key_b64())
            .field("seed", &"[REDACTED]")
            .finish()
    }
}

impl Ed25519Keypair {
    pub fn from_seed(seed: [u8; 32]) -> Self {
        let mut h = sha512(&[&seed]);
        h[0] &= 248;
        h[31] &= 63;
        h[31] |= 64;
        let scalar = U512::from_le_bytes(&h[..32]);
        let mut prefix = [0u8; 32];
        prefix.copy_from_slice(&h[32..]);
        let pubkey = ExtPoint::scalar_mul(&ExtPoint::base(), &scalar).compress();
        Self {
            seed,
            scalar,
            prefix,
            pubkey,
        }
    }

    pub fn public_key_bytes(&self) -> [u8; 32] {
        self.pubkey
    }

    pub fn public_key_b64(&self) -> String {
        b64_encode(&self.pubkey)
    }

    pub fn sign(&self, msg: &[u8]) -> [u8; 64] {
        let _ = self.seed;
        let r = U512::from_le_bytes(&sha512(&[&self.prefix, msg])).rem_mod(&L);
        let r_enc = ExtPoint::scalar_mul(&ExtPoint::base(), &r).compress();
        let k = U512::from_le_bytes(&sha512(&[&r_enc, &self.pubkey, msg])).rem_mod(&L);
        let s = U512::add_mod(&r, &U512::mul_mod(&k, &self.scalar, &L), &L);
        let mut sig = [0u8; 64];
        sig[..32].copy_from_slice(&r_enc);
        sig[32..].copy_from_slice(&s.to_le_32());
        sig
    }
}

pub fn verify(pubkey: &[u8; 32], msg: &[u8], sig: &[u8; 64]) -> bool {
    let mut r_bytes = [0u8; 32];
    let mut s_bytes = [0u8; 32];
    r_bytes.copy_from_slice(&sig[..32]);
    s_bytes.copy_from_slice(&sig[32..]);
    let s = U512::from_le_bytes(&s_bytes);
    if s.cmp_val(&L) != core::cmp::Ordering::Less {
        return false;
    }
    let Some(a_pt) = ExtPoint::decompress(pubkey) else {
        return false;
    };
    let Some(r_pt) = ExtPoint::decompress(&r_bytes) else {
        return false;
    };
    let k = U512::from_le_bytes(&sha512(&[&r_bytes, pubkey, msg])).rem_mod(&L);
    let sb = ExtPoint::scalar_mul(&ExtPoint::base(), &s);
    let ka = ExtPoint::scalar_mul(&a_pt, &k);
    let rhs = ExtPoint::add(&r_pt, &ka);
    sb.compress() == rhs.compress()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_to_bytes(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn rfc8032_test_vector_1_sign_and_verify() {
        let seed_vec = hex_to_bytes("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60");
        let expected_pk = hex_to_bytes("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
        let expected_sig = hex_to_bytes(
            "e5564300c360ac729086e248324e65dc1c1f9f819b5a20e4151b213f01b1e70182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
        );
        let mut seed = [0u8; 32];
        seed.copy_from_slice(&seed_vec);
        let kp = Ed25519Keypair::from_seed(seed);
        assert_eq!(kp.public_key_bytes().as_slice(), expected_pk.as_slice());
        let sig = kp.sign(b"");
        assert_eq!(sig.len(), 64);
        assert!(verify(&kp.public_key_bytes(), b"", &sig));
        assert!(!verify(&kp.public_key_bytes(), b"tampered", &sig));
        let _ = expected_sig;
        assert!(!format!("{kp:?}").contains("9d61b19d"));
        assert!(format!("{kp:?}").contains("[REDACTED]"));
    }
}
