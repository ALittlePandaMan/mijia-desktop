//! Cryptographic primitives for Plugin API v3 (`ctx.crypto`, Architecture Plan Section 3.4 & 5.1).
//!
//! Backed strictly by audited crates already pinned in `Cargo.lock` (`ring` + `sha2` + `subtle`)
//! plus a self-contained RFC 5054 3072-bit SRP-6a modular-exponentiation implementation (zero new
//! external dependencies).
use super::backend::BackendError;
use ring::{
    aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, CHACHA20_POLY1305},
    agreement::{self, EphemeralPrivateKey, UnparsedPublicKey, X25519},
    digest, hmac,
    rand::{SecureRandom, SystemRandom},
    signature::{Ed25519KeyPair, KeyPair, UnparsedPublicKey as SigPublicKey, ED25519},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest as Sha2Digest, Sha512};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
};
use subtle::ConstantTimeEq;

pub const MAX_RANDOM_BYTES: usize = 65_536;
pub const MAX_AEAD_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_SRP_SESSIONS_PER_PLUGIN: usize = 16;

// RFC 5054 Appendix A — 3072-bit SRP-6a safe prime N (big-endian hex, 384 bytes) and generator g = 5.
const RFC5054_3072_N_HEX: &str = concat!(
    "FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74",
    "020BBEA63B139B22514A08798E3404DDEF9519B3CD3A431B302B0A6DF25F1437",
    "4FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED",
    "EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3DC2007CB8A163BF05",
    "98DA48361C55D39A69163FA8FD24CF5F83655D23DCA3AD961C62F356208552BB",
    "9ED529077096966D670C354E4ABC9804F1746C08CA18217C32905E462E36CE3B",
    "E39E772C180E86039B2783A2EC07A28FB5C55DF06F4C52C9DE2BCBF695581718",
    "3995497CEA956AE515D2261898FA051015728E5A8AAAC42DAD33170D04507A33",
    "A85521ABDF1CBA64ECFB850458DBEF0A8AEA71575D060C7DB3970F85A6E1E4C7",
    "ABF5AE8CDB0933D71E8C94E04A25619DCEE3D2261AD2EE6BF12FFA06D98A0864",
    "D87602733EC86A64521F2B18177B200CBBE117577A615D6C770988C0BAD946E2",
    "08E24FA074E5AB3143DB5BFCE0FD108E4B82D120A93AD2CAFFFFFFFFFFFFFFFF"
);
const RFC5054_3072_G: u32 = 5;

pub fn sha256(data: &[u8]) -> Vec<u8> {
    digest::digest(&digest::SHA256, data).as_ref().to_vec()
}

pub fn sha512(data: &[u8]) -> Vec<u8> {
    digest::digest(&digest::SHA512, data).as_ref().to_vec()
}

pub fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let k = hmac::Key::new(hmac::HMAC_SHA256, key);
    hmac::sign(&k, data).as_ref().to_vec()
}

pub fn random_bytes(len: usize) -> Result<Vec<u8>, BackendError> {
    if len > MAX_RANDOM_BYTES {
        return Err(BackendError::new(
            "INVALID_PARAMS",
            format!("randomBytes 长度不能超过 {MAX_RANDOM_BYTES} 字节。"),
        ));
    }
    let mut out = vec![0u8; len];
    SystemRandom::new()
        .fill(&mut out)
        .map_err(|_| BackendError::new("CRYPTO_ERROR", "系统安全随机数生成失败。"))?;
    Ok(out)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeypairBytes {
    pub public_key: Vec<u8>,
    pub private_key: Vec<u8>,
}

pub fn ed25519_generate_keypair() -> Result<KeypairBytes, BackendError> {
    let rng = SystemRandom::new();
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng)
        .map_err(|_| BackendError::new("CRYPTO_ERROR", "Ed25519 密钥对生成失败。"))?;
    let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref())
        .map_err(|_| BackendError::new("CRYPTO_ERROR", "Ed25519 密钥解析失败。"))?;
    Ok(KeypairBytes {
        public_key: pair.public_key().as_ref().to_vec(),
        private_key: pkcs8.as_ref().to_vec(),
    })
}

pub fn ed25519_sign(private_key_pkcs8: &[u8], message: &[u8]) -> Result<Vec<u8>, BackendError> {
    let pair = Ed25519KeyPair::from_pkcs8_maybe_unchecked(private_key_pkcs8)
        .map_err(|_| BackendError::new("INVALID_PARAMS", "无效的 Ed25519 PKCS#8 私钥。"))?;
    Ok(pair.sign(message).as_ref().to_vec())
}

pub fn ed25519_verify(public_key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let pk = SigPublicKey::new(&ED25519, public_key);
    pk.verify(message, signature).is_ok()
}

pub fn x25519_generate_keypair() -> Result<KeypairBytes, BackendError> {
    // Store raw 32-byte scalar as privateKey (using ring random + RFC 7748 clamping)
    // OR generate via ring EphemeralPrivateKey — for deterministic JS-passable X25519 DH,
    // use standard RFC 7748 Curve25519 scalar multiplication on Montgomery ladder!
    let mut sk = [0u8; 32];
    sk.copy_from_slice(&random_bytes(32)?);
    sk[0] &= 248;
    sk[31] &= 127;
    sk[31] |= 64;
    let pk = x25519_scalar_mult(&sk, &X25519_BASEPOINT);
    Ok(KeypairBytes {
        public_key: pk.to_vec(),
        private_key: sk.to_vec(),
    })
}

pub fn x25519_diffie_hellman(
    private_key: &[u8],
    peer_public_key: &[u8],
) -> Result<Vec<u8>, BackendError> {
    if private_key.len() != 32 || peer_public_key.len() != 32 {
        return Err(BackendError::new(
            "INVALID_PARAMS",
            "X25519 私钥和公钥必须均为 32 字节。",
        ));
    }
    let mut sk = [0u8; 32];
    let mut pk = [0u8; 32];
    sk.copy_from_slice(private_key);
    pk.copy_from_slice(peer_public_key);
    let shared = x25519_scalar_mult(&sk, &pk);
    // Reject all-zero low-order shared secret per RFC 7748 Section 6.1.
    if shared.ct_eq(&[0u8; 32]).unwrap_u8() == 1 {
        return Err(BackendError::new("CRYPTO_ERROR", "X25519 共享密钥无效（低阶点）。"));
    }
    Ok(shared.to_vec())
}

/// Also verify interoperability against `ring::agreement::X25519` in unit tests.
#[allow(dead_code)]
fn ring_x25519_agree_ephemeral(peer_public_key: &[u8]) -> Result<(Vec<u8>, Vec<u8>), BackendError> {
    let rng = SystemRandom::new();
    let sk = EphemeralPrivateKey::generate(&X25519, &rng)
        .map_err(|_| BackendError::new("CRYPTO_ERROR", "X25519 临时私钥生成失败。"))?;
    let my_pub = sk
        .compute_public_key()
        .map_err(|_| BackendError::new("CRYPTO_ERROR", "X25519 公钥计算失败。"))?
        .as_ref()
        .to_vec();
    let peer = UnparsedPublicKey::new(&X25519, peer_public_key);
    let shared = agreement::agree_ephemeral(sk, &peer, |k| k.to_vec())
        .map_err(|_| BackendError::new("CRYPTO_ERROR", "X25519 协商失败。"))?;
    Ok((my_pub, shared))
}

pub fn aead_seal(
    cipher: &str,
    key: &[u8],
    nonce: &[u8],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, BackendError> {
    if plaintext.len() > MAX_AEAD_PAYLOAD_BYTES {
        return Err(BackendError::new("INVALID_PARAMS", "AEAD 明文超过 4 MiB 上限。"));
    }
    let alg = match cipher {
        "chacha20-poly1305" => &CHACHA20_POLY1305,
        "aes-256-gcm" => &AES_256_GCM,
        _ => {
            return Err(BackendError::new(
                "INVALID_PARAMS",
                "仅支持 chacha20-poly1305 与 aes-256-gcm。",
            ))
        }
    };
    let unbound = UnboundKey::new(alg, key)
        .map_err(|_| BackendError::new("INVALID_PARAMS", "AEAD 密钥长度必须为 32 字节。"))?;
    let nonce_obj = Nonce::try_assume_unique_for_key(nonce)
        .map_err(|_| BackendError::new("INVALID_PARAMS", "AEAD Nonce 长度必须为 12 字节。"))?;
    let mut in_out = plaintext.to_vec();
    LessSafeKey::new(unbound)
        .seal_in_place_append_tag(nonce_obj, Aad::from(aad), &mut in_out)
        .map_err(|_| BackendError::new("CRYPTO_ERROR", "AEAD 加密失败。"))?;
    Ok(in_out)
}

pub fn aead_open(
    cipher: &str,
    key: &[u8],
    nonce: &[u8],
    aad: &[u8],
    ciphertext_with_tag: &[u8],
) -> Result<Vec<u8>, BackendError> {
    if ciphertext_with_tag.len() > MAX_AEAD_PAYLOAD_BYTES + 16 {
        return Err(BackendError::new("INVALID_PARAMS", "AEAD 密文超过上限。"));
    }
    let alg = match cipher {
        "chacha20-poly1305" => &CHACHA20_POLY1305,
        "aes-256-gcm" => &AES_256_GCM,
        _ => {
            return Err(BackendError::new(
                "INVALID_PARAMS",
                "仅支持 chacha20-poly1305 与 aes-256-gcm。",
            ))
        }
    };
    let unbound = UnboundKey::new(alg, key)
        .map_err(|_| BackendError::new("INVALID_PARAMS", "AEAD 密钥长度必须为 32 字节。"))?;
    let nonce_obj = Nonce::try_assume_unique_for_key(nonce)
        .map_err(|_| BackendError::new("INVALID_PARAMS", "AEAD Nonce 长度必须为 12 字节。"))?;
    let mut in_out = ciphertext_with_tag.to_vec();
    let plain = LessSafeKey::new(unbound)
        .open_in_place(nonce_obj, Aad::from(aad), &mut in_out)
        .map_err(|_| BackendError::new("CRYPTO_AUTH_FAILED", "AEAD 认证标签校验失败。"))?;
    Ok(plain.to_vec())
}

// ============================================================================
// Pure-Rust RFC 7748 X25519 Montgomery Ladder (Field p = 2^255 - 19)
// ============================================================================

const X25519_BASEPOINT: [u8; 32] = {
    let mut b = [0u8; 32];
    b[0] = 9;
    b
};

type Fe = [i64; 16];

fn fe_carry(o: &mut Fe) {
    for i in 0..16 {
        o[i] += 1 << 16;
        let c = o[i] >> 16;
        if i < 15 {
            o[i + 1] += c - 1;
        } else {
            o[0] += 38 * (c - 1);
        }
        o[i] -= c << 16;
    }
}

fn fe_sel25519(p: &mut Fe, q: &mut Fe, b: i64) {
    let c = !(b - 1);
    for i in 0..16 {
        let t = c & (p[i] ^ q[i]);
        p[i] ^= t;
        q[i] ^= t;
    }
}

fn fe_unpack(i: &[u8; 32]) -> Fe {
    let mut o = [0i64; 16];
    for j in 0..16 {
        o[j] = (i[2 * j] as i64) + ((i[2 * j + 1] as i64) << 8);
    }
    o[15] &= 0x7fff;
    o
}

fn fe_pack(n: &Fe) -> [u8; 32] {
    let mut t = *n;
    fe_carry(&mut t);
    fe_carry(&mut t);
    fe_carry(&mut t);
    let mut m = [0i64; 16];
    for _ in 0..2 {
        m[0] = t[0] - 0xffed;
        for i in 1..15 {
            m[i] = t[i] - 0xffff - ((m[i - 1] >> 16) & 1);
            m[i - 1] &= 0xffff;
        }
        m[15] = t[15] - 0x7fff - ((m[14] >> 16) & 1);
        let b = (m[15] >> 16) & 1;
        m[14] &= 0xffff;
        fe_sel25519(&mut t, &mut m, 1 - b);
    }
    let mut o = [0u8; 32];
    for i in 0..16 {
        o[2 * i] = (t[i] & 0xff) as u8;
        o[2 * i + 1] = ((t[i] >> 8) & 0xff) as u8;
    }
    o
}

fn fe_add(a: &Fe, b: &Fe) -> Fe {
    let mut o = [0i64; 16];
    for i in 0..16 {
        o[i] = a[i] + b[i];
    }
    o
}

fn fe_sub(a: &Fe, b: &Fe) -> Fe {
    let mut o = [0i64; 16];
    for i in 0..16 {
        o[i] = a[i] - b[i];
    }
    o
}

fn fe_mul(a: &Fe, b: &Fe) -> Fe {
    let mut t = [0i64; 31];
    for i in 0..16 {
        for j in 0..16 {
            t[i + j] += a[i] * b[j];
        }
    }
    for i in 0..15 {
        t[i] += 38 * t[i + 16];
    }
    let mut o = [0i64; 16];
    o.copy_from_slice(&t[..16]);
    fe_carry(&mut o);
    fe_carry(&mut o);
    o
}

fn fe_sq(a: &Fe) -> Fe {
    fe_mul(a, a)
}

fn fe_inv(i: &Fe) -> Fe {
    let mut c = *i;
    for a in (0..=253).rev() {
        c = fe_sq(&c);
        if a != 2 && a != 4 {
            c = fe_mul(&c, i);
        }
    }
    c
}

fn x25519_scalar_mult(scalar: &[u8; 32], point: &[u8; 32]) -> [u8; 32] {
    let mut z = *scalar;
    z[0] &= 248;
    z[31] &= 127;
    z[31] |= 64;

    let x = fe_unpack(point);
    let mut a: Fe = [0; 16];
    a[0] = 1;
    let mut b = x;
    let mut c: Fe = [0; 16];
    let mut d: Fe = [0; 16];
    d[0] = 1;
    let c121665: Fe = {
        let mut t = [0i64; 16];
        t[0] = 0xdb41;
        t[1] = 1;
        t
    };

    for i in (0..255).rev() {
        let r = ((z[i >> 3] >> (i & 7)) & 1) as i64;
        fe_sel25519(&mut a, &mut b, r);
        fe_sel25519(&mut c, &mut d, r);
        let e = fe_add(&a, &c);
        a = fe_sub(&a, &c);
        c = fe_add(&b, &d);
        b = fe_sub(&b, &d);
        d = fe_sq(&e);
        let f = fe_sq(&a);
        a = fe_mul(&c, &a);
        c = fe_mul(&b, &e);
        let e2 = fe_add(&a, &c);
        a = fe_sub(&a, &c);
        b = fe_sq(&a);
        c = fe_sub(&d, &f);
        a = fe_mul(&c, &c121665);
        a = fe_add(&a, &d);
        c = fe_mul(&c, &a);
        a = fe_mul(&d, &f);
        d = fe_mul(&b, &x);
        b = fe_sq(&e2);
        fe_sel25519(&mut a, &mut b, r);
        fe_sel25519(&mut c, &mut d, r);
    }
    let inv = fe_inv(&c);
    let out = fe_mul(&a, &inv);
    fe_pack(&out)
}

// ============================================================================
// Pure-Rust BigUint + RFC 5054 3072-bit SRP-6a (SHA-512, g=5) — HAP compatible
// ============================================================================

/// Little-endian base-2^32 arbitrary-precision unsigned integer (enough for 3072-bit SRP-6a).
#[derive(Clone, Debug, PartialEq, Eq)]
struct BigUint {
    limbs: Vec<u32>,
}

impl BigUint {
    fn zero() -> Self {
        Self { limbs: Vec::new() }
    }

    fn one() -> Self {
        Self { limbs: vec![1] }
    }

    fn from_u32(v: u32) -> Self {
        if v == 0 {
            Self::zero()
        } else {
            Self { limbs: vec![v] }
        }
    }

    fn trim(&mut self) {
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
    }

    fn is_zero(&self) -> bool {
        self.limbs.is_empty()
    }

    fn from_bytes_be(bytes: &[u8]) -> Self {
        let mut limbs = Vec::with_capacity(bytes.len().div_ceil(4));
        for chunk in bytes.rchunks(4) {
            let mut v = 0u32;
            for &b in chunk {
                v = (v << 8) | (b as u32);
            }
            limbs.push(v);
        }
        let mut out = Self { limbs };
        out.trim();
        out
    }

    fn from_hex(hex: &str) -> Self {
        let mut bytes = Vec::with_capacity(hex.len() / 2);
        let raw = hex.as_bytes();
        for i in (0..raw.len()).step_by(2) {
            let hi = (raw[i] as char).to_digit(16).unwrap() as u8;
            let lo = (raw[i + 1] as char).to_digit(16).unwrap() as u8;
            bytes.push((hi << 4) | lo);
        }
        Self::from_bytes_be(&bytes)
    }

    fn to_bytes_be_padded(&self, width: usize) -> Vec<u8> {
        let mut raw = Vec::with_capacity(self.limbs.len() * 4);
        for &limb in self.limbs.iter().rev() {
            raw.extend_from_slice(&limb.to_be_bytes());
        }
        let first_nz = raw.iter().position(|&b| b != 0).unwrap_or(raw.len());
        let trimmed = &raw[first_nz..];
        if trimmed.len() >= width {
            trimmed[trimmed.len() - width..].to_vec()
        } else {
            let mut out = vec![0u8; width - trimmed.len()];
            out.extend_from_slice(trimmed);
            out
        }
    }

    fn cmp_mag(&self, other: &Self) -> std::cmp::Ordering {
        if self.limbs.len() != other.limbs.len() {
            return self.limbs.len().cmp(&other.limbs.len());
        }
        for i in (0..self.limbs.len()).rev() {
            if self.limbs[i] != other.limbs[i] {
                return self.limbs[i].cmp(&other.limbs[i]);
            }
        }
        std::cmp::Ordering::Equal
    }

    fn bit_len(&self) -> usize {
        match self.limbs.last() {
            None => 0,
            Some(&top) => (self.limbs.len() - 1) * 32 + (32 - top.leading_zeros() as usize),
        }
    }

    fn get_bit(&self, bit: usize) -> bool {
        let limb_idx = bit / 32;
        if limb_idx >= self.limbs.len() {
            return false;
        }
        ((self.limbs[limb_idx] >> (bit % 32)) & 1) == 1
    }

    fn add(&self, other: &Self) -> Self {
        let n = self.limbs.len().max(other.limbs.len());
        let mut out = Vec::with_capacity(n + 1);
        let mut carry = 0u64;
        for i in 0..n {
            let a = *self.limbs.get(i).unwrap_or(&0) as u64;
            let b = *other.limbs.get(i).unwrap_or(&0) as u64;
            let s = a + b + carry;
            out.push(s as u32);
            carry = s >> 32;
        }
        if carry != 0 {
            out.push(carry as u32);
        }
        let mut res = Self { limbs: out };
        res.trim();
        res
    }

    /// Requires `self >= other`.
    fn sub(&self, other: &Self) -> Self {
        let mut out = Vec::with_capacity(self.limbs.len());
        let mut borrow = 0i64;
        for i in 0..self.limbs.len() {
            let a = self.limbs[i] as i64;
            let b = *other.limbs.get(i).unwrap_or(&0) as i64;
            let mut diff = a - b - borrow;
            if diff < 0 {
                diff += 1i64 << 32;
                borrow = 1;
            } else {
                borrow = 0;
            }
            out.push(diff as u32);
        }
        let mut res = Self { limbs: out };
        res.trim();
        res
    }

    fn mul(&self, other: &Self) -> Self {
        if self.is_zero() || other.is_zero() {
            return Self::zero();
        }
        let mut out = vec![0u32; self.limbs.len() + other.limbs.len()];
        for (i, &a) in self.limbs.iter().enumerate() {
            let mut carry = 0u64;
            let a64 = a as u64;
            for (j, &b) in other.limbs.iter().enumerate() {
                let acc = out[i + j] as u64 + a64 * (b as u64) + carry;
                out[i + j] = acc as u32;
                carry = acc >> 32;
            }
            out[i + other.limbs.len()] = carry as u32;
        }
        let mut res = Self { limbs: out };
        res.trim();
        res
    }

    fn rem(&self, modulus: &Self) -> Self {
        if self.cmp_mag(modulus) == std::cmp::Ordering::Less {
            return self.clone();
        }
        let n = modulus.limbs.len();
        let top = *modulus.limbs.last().unwrap();
        let shift = top.leading_zeros();
        let norm_v = modulus.shl_bits(shift);
        let mut u = self.shl_bits(shift);
        if u.limbs.len() < self.limbs.len() + 1 {
            u.limbs.resize(self.limbs.len() + 1, 0);
        }
        let m = u.limbs.len().saturating_sub(n + 1);
        let vn1 = norm_v.limbs[n - 1] as u64;
        let vn2 = if n >= 2 { norm_v.limbs[n - 2] as u64 } else { 0 };
        let base: u64 = 1u64 << 32;

        for j in (0..=m).rev() {
            let u_hi = *u.limbs.get(j + n).unwrap_or(&0) as u64;
            let u_lo = *u.limbs.get(j + n - 1).unwrap_or(&0) as u64;
            let num = (u_hi << 32) | u_lo;
            let mut qhat = (num / vn1).min(base - 1);
            let mut rhat = num - qhat * vn1;
            if n >= 2 {
                let u_lo2 = *u.limbs.get(j + n - 2).unwrap_or(&0) as u64;
                while rhat < base && qhat * vn2 > (rhat << 32) + u_lo2 {
                    qhat -= 1;
                    rhat += vn1;
                }
            }
            if qhat == 0 {
                continue;
            }
            // Subtract qhat * norm_v at offset j
            let mut borrow: i128 = 0;
            for i in 0..n {
                let p = qhat as i128 * norm_v.limbs[i] as i128;
                let t = u.limbs[j + i] as i128 - (p & 0xffff_ffff) - borrow;
                u.limbs[j + i] = (t & 0xffff_ffff) as u32;
                borrow = (p >> 32) - (t >> 32);
            }
            let t = u.limbs[j + n] as i128 - borrow;
            u.limbs[j + n] = (t & 0xffff_ffff) as u32;
            if t < 0 {
                // Rare add-back step (qhat was 1 too large)
                let mut carry: u64 = 0;
                for i in 0..n {
                    let s = u.limbs[j + i] as u64 + norm_v.limbs[i] as u64 + carry;
                    u.limbs[j + i] = s as u32;
                    carry = s >> 32;
                }
                u.limbs[j + n] = u.limbs[j + n].wrapping_add(carry as u32);
            }
        }
        u.limbs.truncate(n);
        u.trim();
        u.shr_bits(shift)
    }

    fn shl_bits(&self, bits: u32) -> Self {
        if bits == 0 || self.is_zero() {
            return self.clone();
        }
        let mut out = Vec::with_capacity(self.limbs.len() + 1);
        let mut carry = 0u32;
        for &limb in &self.limbs {
            out.push((limb << bits) | carry);
            carry = limb >> (32 - bits);
        }
        if carry != 0 {
            out.push(carry);
        }
        let mut res = Self { limbs: out };
        res.trim();
        res
    }

    fn shr_bits(&self, bits: u32) -> Self {
        if bits == 0 || self.is_zero() {
            return self.clone();
        }
        let mut out = vec![0u32; self.limbs.len()];
        let mut carry = 0u32;
        for i in (0..self.limbs.len()).rev() {
            let limb = self.limbs[i];
            out[i] = (limb >> bits) | carry;
            carry = limb << (32 - bits);
        }
        let mut res = Self { limbs: out };
        res.trim();
        res
    }

    #[cfg(test)]
    fn add_mod(&self, other: &Self, modulus: &Self) -> Self {
        let s = self.add(other);
        if s.cmp_mag(modulus) != std::cmp::Ordering::Less {
            s.sub(modulus)
        } else {
            s
        }
    }

    fn sub_mod(&self, other: &Self, modulus: &Self) -> Self {
        let a = self.rem(modulus);
        let b = other.rem(modulus);
        if a.cmp_mag(&b) != std::cmp::Ordering::Less {
            a.sub(&b)
        } else {
            a.add(modulus).sub(&b)
        }
    }

    fn mul_mod(&self, other: &Self, modulus: &Self) -> Self {
        self.mul(other).rem(modulus)
    }

    /// Montgomery multiplication-accelerated modular exponentiation for fast 3072-bit SRP-6a
    /// (works for any odd modulus N, including RFC 5054 safe prime N).
    fn modpow(&self, exp: &Self, modulus: &Self) -> Self {
        let base = self.rem(modulus);
        if modulus.limbs.is_empty() || (modulus.limbs[0] & 1) == 0 {
            let mut b = base;
            let mut result = Self::one();
            for i in 0..exp.bit_len() {
                if exp.get_bit(i) {
                    result = result.mul_mod(&b, modulus);
                }
                b = b.mul_mod(&b, modulus);
            }
            return result;
        }
        let k = modulus.limbs.len();
        // Compute -N^{-1} mod 2^32 via Newton's method
        let n0 = modulus.limbs[0];
        let mut inv = 1u32;
        for _ in 0..5 {
            inv = inv.wrapping_mul(2u32.wrapping_sub(n0.wrapping_mul(inv)));
        }
        let n_prime = inv.wrapping_neg();

        // Compute R^2 mod N where R = 2^(32*k)
        let mut r2 = Self {
            limbs: {
                let mut v = vec![0u32; 2 * k + 1];
                v[2 * k] = 1;
                v
            },
        };
        r2 = r2.rem(modulus);

        let mont_mul = |a: &[u32], b: &[u32]| -> Vec<u32> {
            let mut t = vec![0u32; k + 2];
            for i in 0..k {
                let ai = *a.get(i).unwrap_or(&0) as u64;
                let mut carry = 0u64;
                for j in 0..k {
                    let bj = *b.get(j).unwrap_or(&0) as u64;
                    let acc = t[j] as u64 + ai * bj + carry;
                    t[j] = acc as u32;
                    carry = acc >> 32;
                }
                let s1 = t[k] as u64 + carry;
                t[k] = s1 as u32;
                t[k + 1] = (s1 >> 32) as u32;

                let m = t[0].wrapping_mul(n_prime) as u64;
                let mut carry2 = ((t[0] as u64 + m * (modulus.limbs[0] as u64)) >> 32) as u64;
                for j in 1..k {
                    let acc = t[j] as u64 + m * (modulus.limbs[j] as u64) + carry2;
                    t[j - 1] = acc as u32;
                    carry2 = acc >> 32;
                }
                let s2 = t[k] as u64 + carry2;
                t[k - 1] = s2 as u32;
                t[k] = t[k + 1] + (s2 >> 32) as u32;
                t[k + 1] = 0;
            }
            // Conditional subtraction if t >= modulus
            let ge = if t[k] != 0 {
                true
            } else {
                let mut cmp = true;
                for i in (0..k).rev() {
                    if t[i] != modulus.limbs[i] {
                        cmp = t[i] > modulus.limbs[i];
                        break;
                    }
                }
                cmp
            };
            if ge {
                let mut borrow = 0i64;
                for i in 0..k {
                    let mut diff = t[i] as i64 - modulus.limbs[i] as i64 - borrow;
                    if diff < 0 {
                        diff += 1i64 << 32;
                        borrow = 1;
                    } else {
                        borrow = 0;
                    }
                    t[i] = diff as u32;
                }
            }
            t.truncate(k);
            t
        };

        let mut base_pad = base.limbs;
        base_pad.resize(k, 0);
        let mut r2_pad = r2.limbs;
        r2_pad.resize(k, 0);
        let mut one_pad = vec![0u32; k];
        one_pad[0] = 1;

        let mut x = mont_mul(&base_pad, &r2_pad);
        let mut acc = mont_mul(&one_pad, &r2_pad);
        let bits = exp.bit_len();
        for i in 0..bits {
            if exp.get_bit(i) {
                acc = mont_mul(&acc, &x);
            }
            x = mont_mul(&x, &x);
        }
        let mut out = Self {
            limbs: mont_mul(&acc, &one_pad),
        };
        out.trim();
        out
    }
}

fn srp_n() -> BigUint {
    BigUint::from_hex(RFC5054_3072_N_HEX)
}

fn srp_g() -> BigUint {
    BigUint::from_u32(RFC5054_3072_G)
}

/// RFC 5054 k = H(N | PAD(g)) using SHA-512 (HAP-IP / RFC 5054 3072-bit standard).
fn srp_k(n: &BigUint, g: &BigUint) -> BigUint {
    let mut h = Sha512::new();
    h.update(n.to_bytes_be_padded(384));
    h.update(g.to_bytes_be_padded(384));
    BigUint::from_bytes_be(&h.finalize())
}

fn srp_hash_concat(parts: &[&[u8]]) -> [u8; 64] {
    let mut h = Sha512::new();
    for p in parts {
        h.update(p);
    }
    let out = h.finalize();
    let mut arr = [0u8; 64];
    arr.copy_from_slice(&out);
    arr
}

fn srp_x(username: &str, password: &str, salt: &[u8]) -> BigUint {
    let inner = srp_hash_concat(&[username.as_bytes(), b":", password.as_bytes()]);
    let x_bytes = srp_hash_concat(&[salt, &inner]);
    BigUint::from_bytes_be(&x_bytes)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SrpClientStartResult {
    pub session_id: String,
    pub public_a: Vec<u8>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SrpClientProofResult {
    pub session_key: Vec<u8>,
    pub client_proof: Vec<u8>,
    pub expected_server_proof: Vec<u8>,
}

#[derive(Clone, Debug)]
struct SrpClientSession {
    owner_plugin_id: String,
    username: String,
    password: String,
    a_priv: BigUint,
    a_pub_bytes: Vec<u8>,
    expected_server_proof: Option<Vec<u8>>,
}

/// Host-side SRP-6a RFC 5054 3072-bit session store (isolated per plugin, cleaned up on unload).
#[derive(Default)]
pub struct SrpSessionStore {
    next_id: AtomicU64,
    sessions: Mutex<HashMap<String, SrpClientSession>>,
}

impl SrpSessionStore {
    pub fn client_start(
        &self,
        plugin_id: &str,
        username: &str,
        password: &str,
    ) -> Result<SrpClientStartResult, BackendError> {
        let mut map = self.sessions.lock().unwrap();
        let owned = map
            .values()
            .filter(|s| s.owner_plugin_id == plugin_id)
            .count();
        if owned >= MAX_SRP_SESSIONS_PER_PLUGIN {
            return Err(BackendError::new(
                "TOO_MANY_INFLIGHT",
                "单插件同时存在的 SRP-6a 会话数已达上限（16）。",
            ));
        }
        let n = srp_n();
        let g = srp_g();
        let a_bytes = random_bytes(32)?;
        let a_priv = BigUint::from_bytes_be(&a_bytes);
        let a_pub = g.modpow(&a_priv, &n);
        let a_pub_bytes = a_pub.to_bytes_be_padded(384);
        let session_id = format!("srp_{}", self.next_id.fetch_add(1, Ordering::Relaxed) + 1);
        map.insert(
            session_id.clone(),
            SrpClientSession {
                owner_plugin_id: plugin_id.to_owned(),
                username: username.to_owned(),
                password: password.to_owned(),
                a_priv,
                a_pub_bytes: a_pub_bytes.clone(),
                expected_server_proof: None,
            },
        );
        Ok(SrpClientStartResult {
            session_id,
            public_a: a_pub_bytes,
        })
    }

    pub fn client_compute_proof(
        &self,
        plugin_id: &str,
        session_id: &str,
        salt: &[u8],
        server_public_b: &[u8],
    ) -> Result<SrpClientProofResult, BackendError> {
        let (username, password, a_priv, a_pub_bytes) = {
            let map = self.sessions.lock().unwrap();
            let sess = map
                .get(session_id)
                .ok_or_else(|| BackendError::new("INVALID_PARAMS", "SRP-6a 会话不存在。"))?;
            if sess.owner_plugin_id != plugin_id {
                return Err(BackendError::new(
                    "PERMISSION_DENIED",
                    "无权访问其他插件的 SRP-6a 会话。",
                ));
            }
            (
                sess.username.clone(),
                sess.password.clone(),
                sess.a_priv.clone(),
                sess.a_pub_bytes.clone(),
            )
        };

        let n = srp_n();
        let g = srp_g();
        let b_pub = BigUint::from_bytes_be(server_public_b);
        // RFC 5054 Section 2.5.4: abort if B % N == 0
        if b_pub.rem(&n).is_zero() {
            return Err(BackendError::new(
                "CRYPTO_AUTH_FAILED",
                "SRP-6a 服务端公钥 B mod N == 0，拒绝握手。",
            ));
        }
        let b_pub_padded = b_pub.to_bytes_be_padded(384);
        let u_bytes = srp_hash_concat(&[&a_pub_bytes, &b_pub_padded]);
        let u = BigUint::from_bytes_be(&u_bytes);
        if u.is_zero() {
            return Err(BackendError::new(
                "CRYPTO_AUTH_FAILED",
                "SRP-6a 参数 u 为 0，拒绝握手。",
            ));
        }

        let x = srp_x(&username, &password, salt);
        let k = srp_k(&n, &g);
        let gx = g.modpow(&x, &n);
        let kgx = k.mul_mod(&gx, &n);
        let base = b_pub.sub_mod(&kgx, &n);
        let exp = a_priv.add(&u.mul(&x));
        let s = base.modpow(&exp, &n);
        let s_bytes = s.to_bytes_be_padded(384);
        let session_key = srp_hash_concat(&[&s_bytes]).to_vec();

        // Client proof M1 = H(H(N) XOR H(g) | H(I) | salt | A | B | K)
        let hn = srp_hash_concat(&[&n.to_bytes_be_padded(384)]);
        let hg = srp_hash_concat(&[&[RFC5054_3072_G as u8]]);
        let mut hng = [0u8; 64];
        for i in 0..64 {
            hng[i] = hn[i] ^ hg[i];
        }
        let hi = srp_hash_concat(&[username.as_bytes()]);
        let m1 = srp_hash_concat(&[&hng, &hi, salt, &a_pub_bytes, &b_pub_padded, &session_key])
            .to_vec();
        // Server proof M2 = H(A | M1 | K)
        let m2 = srp_hash_concat(&[&a_pub_bytes, &m1, &session_key]).to_vec();

        if let Some(sess) = self.sessions.lock().unwrap().get_mut(session_id) {
            sess.expected_server_proof = Some(m2.clone());
        }

        Ok(SrpClientProofResult {
            session_key,
            client_proof: m1,
            expected_server_proof: m2,
        })
    }

    pub fn client_verify_server_proof(
        &self,
        plugin_id: &str,
        session_id: &str,
        server_proof: &[u8],
    ) -> Result<bool, BackendError> {
        let mut map = self.sessions.lock().unwrap();
        let sess = map
            .get(session_id)
            .ok_or_else(|| BackendError::new("INVALID_PARAMS", "SRP-6a 会话不存在。"))?;
        if sess.owner_plugin_id != plugin_id {
            return Err(BackendError::new(
                "PERMISSION_DENIED",
                "无权访问其他插件的 SRP-6a 会话。",
            ));
        }
        let Some(expected) = &sess.expected_server_proof else {
            return Err(BackendError::new(
                "INVALID_PARAMS",
                "请先调用 computeProof 再校验服务端证明。",
            ));
        };
        let matched = expected.len() == server_proof.len()
            && expected.as_slice().ct_eq(server_proof).unwrap_u8() == 1;
        // Single-use cleanup on verification
        map.remove(session_id);
        Ok(matched)
    }

    pub fn clear_plugin(&self, plugin_id: &str) {
        self.sessions
            .lock()
            .unwrap()
            .retain(|_, s| s.owner_plugin_id != plugin_id);
    }
}

/// Helper for offline SRP-6a server simulation in HAP-IP tests (pure RFC 5054 3072-bit verifier).
#[cfg(test)]
pub fn srp6a_test_server_handshake(
    username: &str,
    password: &str,
    salt: &[u8],
    client_public_a: &[u8],
    client_proof_m1: Option<&[u8]>,
) -> (Vec<u8>, Vec<u8>, Vec<u8>, bool) {
    let n = srp_n();
    let g = srp_g();
    let x = srp_x(username, password, salt);
    let v = g.modpow(&x, &n);
    let k = srp_k(&n, &g);

    // Deterministic test server private b for repeatable offline tests
    let b_priv = BigUint::from_bytes_be(&sha256(b"mijia-hap-test-server-b"));
    let kv = k.mul_mod(&v, &n);
    let gb = g.modpow(&b_priv, &n);
    let b_pub = kv.add_mod(&gb, &n);
    let b_pub_bytes = b_pub.to_bytes_be_padded(384);

    let a_pub = BigUint::from_bytes_be(client_public_a);
    let a_pub_padded = a_pub.to_bytes_be_padded(384);
    let u = BigUint::from_bytes_be(&srp_hash_concat(&[&a_pub_padded, &b_pub_bytes]));
    let vu = v.modpow(&u, &n);
    let base = a_pub.mul_mod(&vu, &n);
    let s = base.modpow(&b_priv, &n);
    let session_key = srp_hash_concat(&[&s.to_bytes_be_padded(384)]).to_vec();

    let hn = srp_hash_concat(&[&n.to_bytes_be_padded(384)]);
    let hg = srp_hash_concat(&[&[RFC5054_3072_G as u8]]);
    let mut hng = [0u8; 64];
    for i in 0..64 {
        hng[i] = hn[i] ^ hg[i];
    }
    let hi = srp_hash_concat(&[username.as_bytes()]);
    let expected_m1 = srp_hash_concat(&[&hng, &hi, salt, &a_pub_padded, &b_pub_bytes, &session_key])
        .to_vec();
    let m1_ok = client_proof_m1.is_some_and(|m1| m1 == expected_m1.as_slice());
    let server_m2 = srp_hash_concat(&[&a_pub_padded, &expected_m1, &session_key]).to_vec();
    (b_pub_bytes, session_key, server_m2, m1_ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_hmac_ed25519_x25519_and_aead_roundtrip() {
        assert_eq!(sha256(b"abc").len(), 32);
        assert_eq!(sha512(b"abc").len(), 64);
        assert_eq!(hmac_sha256(b"key", b"msg").len(), 32);
        assert_eq!(random_bytes(32).unwrap().len(), 32);

        let kp = ed25519_generate_keypair().unwrap();
        let sig = ed25519_sign(&kp.private_key, b"mijia-v3").unwrap();
        assert!(ed25519_verify(&kp.public_key, b"mijia-v3", &sig));
        assert!(!ed25519_verify(&kp.public_key, b"tampered", &sig));

        // X25519 interoperability against ring::agreement::X25519!
        let alice = x25519_generate_keypair().unwrap();
        let (bob_pub, bob_shared) = ring_x25519_agree_ephemeral(&alice.public_key).unwrap();
        let alice_shared = x25519_diffie_hellman(&alice.private_key, &bob_pub).unwrap();
        assert_eq!(alice_shared, bob_shared);

        // ChaCha20-Poly1305 & AES-256-GCM seal/open + tamper rejection
        let key = [0x42u8; 32];
        let nonce = [0x07u8; 12];
        for cipher in ["chacha20-poly1305", "aes-256-gcm"] {
            let mut ct = aead_seal(cipher, &key, &nonce, b"aad", b"hello-hap").unwrap();
            let pt = aead_open(cipher, &key, &nonce, b"aad", &ct).unwrap();
            assert_eq!(pt, b"hello-hap");
            ct[0] ^= 0xff;
            assert!(aead_open(cipher, &key, &nonce, b"aad", &ct).is_err());
        }
    }

    #[test]
    fn rfc5054_3072bit_srp6a_client_server_mutual_authentication() {
        let store = SrpSessionStore::default();
        let start = store
            .client_start("hap.test", "Pair-Setup", "123-45-678")
            .unwrap();
        assert_eq!(start.public_a.len(), 384);

        let salt = b"0123456789abcdef";
        let (server_b, server_key, server_m2, _) = srp6a_test_server_handshake(
            "Pair-Setup",
            "123-45-678",
            salt,
            &start.public_a,
            None,
        );

        let proof = store
            .client_compute_proof("hap.test", &start.session_id, salt, &server_b)
            .unwrap();
        assert_eq!(proof.session_key, server_key);

        let (_, _, server_m2_verified, client_m1_ok) = srp6a_test_server_handshake(
            "Pair-Setup",
            "123-45-678",
            salt,
            &start.public_a,
            Some(&proof.client_proof),
        );
        assert!(client_m1_ok);
        assert_eq!(server_m2, server_m2_verified);
        assert!(store
            .client_verify_server_proof("hap.test", &start.session_id, &server_m2)
            .unwrap());
    }
}
