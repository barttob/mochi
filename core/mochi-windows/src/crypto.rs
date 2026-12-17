//! Hashing and signatures with Windows' own cryptography (CNG): SHA-256 and ECDSA P-256 for signed updates.

use windows::Win32::Security::Cryptography::{
    BCRYPT_ECCKEY_BLOB, BCRYPT_ECCPRIVATE_BLOB, BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDSA_P256_ALG_HANDLE,
    BCRYPT_ECDSA_PUBLIC_P256_MAGIC, BCRYPT_FLAGS, BCRYPT_KEY_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCryptDestroyKey,
    BCryptExportKey, BCryptFinalizeKeyPair, BCryptGenerateKeyPair, BCryptHash, BCryptImportKeyPair, BCryptSignHash,
    BCryptVerifySignature,
};
use windows::core::PCWSTR;

/// The size of one P-256 coordinate or scalar, in bytes.
const SIZE: usize = 32;
/// The `BCRYPT_ECCKEY_BLOB` header before the key's numbers.
const HEADER: usize = size_of::<BCRYPT_ECCKEY_BLOB>();

/// SHA-256 of `bytes`.
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    let mut digest = [0; 32];
    // The SHA-256 pseudo-handle needs no provider to open or close; hashing into a buffer of the digest's size
    // cannot fail.
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut digest) };
    debug_assert!(status.is_ok(), "BCryptHash failed: {status:?}");
    digest
}

/// A new ECDSA P-256 key pair: the private key as Windows exports it (`BCRYPT_ECCPRIVATE_BLOB`), and the public key
/// as X then Y (32 bytes each, big-endian).
pub fn generate_key() -> crate::Result<(Vec<u8>, [u8; 64])> {
    let mut handle = BCRYPT_KEY_HANDLE::default();
    unsafe { BCryptGenerateKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, &mut handle, 256, 0) }.ok()?;
    let key = Key(handle);
    unsafe { BCryptFinalizeKeyPair(key.0, 0) }.ok()?;
    let mut size = 0;
    unsafe { BCryptExportKey(key.0, None, BCRYPT_ECCPRIVATE_BLOB, None, &mut size, 0) }.ok()?;
    let mut blob = vec![0; size as usize];
    unsafe { BCryptExportKey(key.0, None, BCRYPT_ECCPRIVATE_BLOB, Some(&mut blob), &mut size, 0) }.ok()?;
    blob.truncate(size as usize);
    // The private blob is the header, then X, Y and d.
    let public = blob.get(HEADER..HEADER + 2 * SIZE).and_then(|xy| <[u8; 64]>::try_from(xy).ok());
    let public = public.ok_or_else(|| crate::Error::from(windows::Win32::Foundation::NTE_BAD_DATA))?;
    Ok((blob, public))
}

/// The ECDSA P-256 signature of SHA-256(`message`) as r then s (32 bytes each), with a private key from
/// `generate_key`.
pub fn sign(private_key: &[u8], message: &[u8]) -> crate::Result<[u8; 64]> {
    let key = Key::import(BCRYPT_ECCPRIVATE_BLOB, private_key)?;
    let digest = sha256(message);
    let mut signature = [0; 64];
    let mut size = 0;
    unsafe { BCryptSignHash(key.0, None, &digest, Some(&mut signature), &mut size, BCRYPT_FLAGS(0)) }.ok()?;
    if size as usize != signature.len() {
        return Err(windows::Win32::Foundation::NTE_BAD_SIGNATURE.into());
    }
    Ok(signature)
}

/// Whether `signature` (r then s) signs SHA-256(`message`) for `public_key` (X then Y).
pub fn verify(public_key: &[u8; 64], message: &[u8], signature: &[u8; 64]) -> bool {
    let mut blob = Vec::with_capacity(HEADER + public_key.len());
    blob.extend_from_slice(&BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes());
    blob.extend_from_slice(&(SIZE as u32).to_le_bytes());
    blob.extend_from_slice(public_key);
    let Ok(key) = Key::import(BCRYPT_ECCPUBLIC_BLOB, &blob) else { return false };
    let digest = sha256(message);
    unsafe { BCryptVerifySignature(key.0, None, &digest, signature, BCRYPT_FLAGS(0)) }.is_ok()
}

/// A CNG key, destroyed on drop.
struct Key(BCRYPT_KEY_HANDLE);

impl Key {
    /// A P-256 key from a blob of `kind` (`BCRYPT_ECCPRIVATE_BLOB` or `BCRYPT_ECCPUBLIC_BLOB`).
    fn import(kind: PCWSTR, blob: &[u8]) -> crate::Result<Self> {
        let mut handle = BCRYPT_KEY_HANDLE::default();
        unsafe { BCryptImportKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, None, kind, &mut handle, blob, 0) }.ok()?;
        Ok(Self(handle))
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        let _ = unsafe { BCryptDestroyKey(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_the_standard_vector() {
        let expected = [
            0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22, 0x23, 0xb0, 0x03,
            0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00, 0x15, 0xad,
        ];
        assert_eq!(sha256(b"abc"), expected);
    }

    #[test]
    fn signatures_verify_only_for_their_message() {
        let (private, public) = generate_key().unwrap();
        let signature = sign(&private, b"mochi 1.0").unwrap();
        assert!(verify(&public, b"mochi 1.0", &signature));
        assert!(!verify(&public, b"mochi 1.1", &signature));
        let mut changed = signature;
        changed[10] ^= 1;
        assert!(!verify(&public, b"mochi 1.0", &changed));
        let (_, other) = generate_key().unwrap();
        assert!(!verify(&other, b"mochi 1.0", &signature));
    }

    #[test]
    fn refuses_keys_that_are_not_p256_private_keys() {
        assert!(sign(&[0; 8], b"x").is_err());
        assert!(!verify(&[0; 64], b"x", &[0; 64]));
    }
}
