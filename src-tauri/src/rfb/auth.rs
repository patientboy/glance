//! RFB authentication: classic VNC (DES challenge) and Apple Remote Desktop (type 30),
//! which is what macOS Screen Sharing uses to log in with a macOS username + password.

use aes::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
use aes::Aes128;
use des::Des;
use md5::{Digest, Md5};
use num_bigint::BigUint;
use rand::RngCore;

/// VNC auth: DES-encrypt the 16-byte challenge with the password (max 8 chars),
/// each key byte bit-reversed (a quirk of the original implementation).
pub fn vnc_response(password: &str, challenge: &[u8; 16]) -> [u8; 16] {
    let mut key = [0u8; 8];
    for (i, b) in password.bytes().take(8).enumerate() {
        key[i] = b.reverse_bits();
    }
    let cipher = Des::new(GenericArray::from_slice(&key));
    let mut out = *challenge;
    for chunk in out.chunks_mut(8) {
        cipher.encrypt_block(GenericArray::from_mut_slice(chunk));
    }
    out
}

pub struct ArdReply {
    /// 128 bytes: AES-128-ECB(username[64] ++ password[64]).
    pub ciphertext: [u8; 128],
    /// Client's Diffie-Hellman public key, left-padded to the prime's length.
    pub client_pub: Vec<u8>,
}

/// ARD auth: Diffie-Hellman with the server's parameters, MD5(shared secret) is the
/// AES key, credentials go as two NUL-terminated, random-padded 64-byte fields.
pub fn ard_response(generator: u16, prime: &[u8], server_pub: &[u8], user: &str, pass: &str) -> ArdReply {
    let mut rng = rand::thread_rng();
    let len = prime.len();
    let p = BigUint::from_bytes_be(prime);
    let g = BigUint::from(generator);

    let mut rnd = vec![0u8; len];
    rng.fill_bytes(&mut rnd);
    let private = BigUint::from_bytes_be(&rnd) % &p;

    let client_pub = pad(g.modpow(&private, &p).to_bytes_be(), len);
    let shared = pad(BigUint::from_bytes_be(server_pub).modpow(&private, &p).to_bytes_be(), len);
    let key = Md5::digest(&shared);

    let mut creds = [0u8; 128];
    rng.fill_bytes(&mut creds);
    put_cstr(&mut creds[..64], user);
    put_cstr(&mut creds[64..], pass);

    let aes = Aes128::new(GenericArray::from_slice(&key));
    for chunk in creds.chunks_mut(16) {
        aes.encrypt_block(GenericArray::from_mut_slice(chunk));
    }
    ArdReply { ciphertext: creds, client_pub }
}

fn put_cstr(dst: &mut [u8], s: &str) {
    let b = s.as_bytes();
    let n = b.len().min(dst.len() - 1);
    dst[..n].copy_from_slice(&b[..n]);
    dst[n] = 0;
}

fn pad(v: Vec<u8>, len: usize) -> Vec<u8> {
    if v.len() >= len {
        v[v.len() - len..].to_vec()
    } else {
        let mut out = vec![0; len - v.len()];
        out.extend(v);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aes::cipher::BlockDecrypt;

    /// Play the server's half of the exchange and check it recovers the credentials.
    #[test]
    fn ard_roundtrip() {
        // 2^127 - 1 (a Mersenne prime), 16 bytes.
        let p = (BigUint::from(1u8) << 127u32) - 1u8;
        let prime = pad(p.to_bytes_be(), 16);
        let server_priv = BigUint::from(0x1234_5678_9abc_def1u64);
        let server_pub = pad(BigUint::from(2u8).modpow(&server_priv, &p).to_bytes_be(), 16);

        let reply = ard_response(2, &prime, &server_pub, "ben", "hunter2");

        let shared = pad(BigUint::from_bytes_be(&reply.client_pub).modpow(&server_priv, &p).to_bytes_be(), 16);
        let key = Md5::digest(&shared);
        let aes = Aes128::new(GenericArray::from_slice(&key));
        let mut plain = reply.ciphertext;
        for chunk in plain.chunks_mut(16) {
            aes.decrypt_block(GenericArray::from_mut_slice(chunk));
        }
        assert_eq!(&plain[..4], b"ben\0");
        assert_eq!(&plain[64..72], b"hunter2\0");
    }

    #[test]
    fn vnc_response_is_deterministic_des() {
        let a = vnc_response("password", &[7; 16]);
        let b = vnc_response("password", &[7; 16]);
        assert_eq!(a, b);
        assert_ne!(a, [7; 16]);
        // Identical 8-byte halves of the challenge encrypt identically (ECB).
        assert_eq!(a[..8], a[8..]);
    }
}
