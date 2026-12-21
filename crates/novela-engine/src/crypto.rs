use aes_gcm::{aead::Aead, Aes256Gcm, KeyInit, Nonce};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use novela_core::{NovelaError, Result};
use serde_json::Value;

pub fn decrypt_nvs1_text(text: &str, key_hex: &str) -> Result<Option<String>> {
    let Some(encoded) = text.trim().strip_prefix("NVS1:") else {
        return Ok(None);
    };
    let key = hex::decode(key_hex.trim())
        .map_err(|_| NovelaError::InvalidSource("NVS1 key is not valid hex".into()))?;
    if key.len() != 32 {
        return Err(NovelaError::InvalidSource(
            "NVS1 key must be 32 bytes (64 hex chars)".into(),
        ));
    }
    let raw = STANDARD
        .decode(
            encoded
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect::<String>(),
        )
        .map_err(|_| NovelaError::InvalidSource("invalid NVS1 base64".into()))?;
    decrypt_nvs1_bytes(&raw, &key).map(Some)
}

pub fn decrypt_nvs1_bytes(raw: &[u8], key: &[u8]) -> Result<String> {
    if raw.len() < 4 + 12 + 16 || &raw[..4] != b"NVS1" {
        return Err(NovelaError::InvalidSource("invalid NVS1 package".into()));
    }
    let cipher = Aes256Gcm::new_from_slice(key)
        .map_err(|_| NovelaError::InvalidSource("invalid NVS1 key length".into()))?;
    let nonce = Nonce::try_from(&raw[4..16])
        .map_err(|_| NovelaError::InvalidSource("invalid NVS1 nonce".into()))?;
    let plain = cipher
        .decrypt(&nonce, &raw[16..])
        .map_err(|_| NovelaError::InvalidSource("NVS1 decryption failed".into()))?;
    String::from_utf8(plain)
        .map_err(|_| NovelaError::InvalidSource("NVS1 plaintext is not UTF-8".into()))
}

/// Recursively decrypt every `NVS1:` string leaf. The key is supplied by the
/// host (environment/local config) and is never embedded in this repository.
pub fn decrypt_nvs1_value(value: &mut Value, key_hex: Option<&str>) -> Result<usize> {
    match value {
        Value::String(s) if s.trim_start().starts_with("NVS1:") => {
            let key = key_hex.ok_or_else(|| {
                NovelaError::InvalidSource(
                    "source contains NVS1 fields; set NVS1_KEY_HEX in local environment".into(),
                )
            })?;
            if let Some(plain) = decrypt_nvs1_text(s, key)? {
                *s = plain;
                Ok(1)
            } else {
                Ok(0)
            }
        }
        Value::Array(items) => items
            .iter_mut()
            .map(|v| decrypt_nvs1_value(v, key_hex))
            .sum(),
        Value::Object(map) => map
            .values_mut()
            .map(|v| decrypt_nvs1_value(v, key_hex))
            .sum(),
        _ => Ok(0),
    }
}

pub fn base64_encode(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

pub fn base64_decode_lenient(text: &str) -> Result<Vec<u8>> {
    let mut clean: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '-' => '+',
            '_' => '/',
            other => other,
        })
        .collect();
    while !clean.len().is_multiple_of(4) {
        clean.push('=');
    }
    STANDARD
        .decode(clean)
        .map_err(|e| NovelaError::ParseRule(format!("base64 decode: {e}")))
}

use aes::{Aes128, Aes192, Aes256};
use cbc::{Decryptor as CbcDecryptor, Encryptor as CbcEncryptor};
use cipher::{block_padding::Pkcs7, BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use des::{Des, TdesEde3};
use digest::Digest;
use ecb::{Decryptor as EcbDecryptor, Encryptor as EcbEncryptor};
use hmac::{Hmac, Mac};
use sha1::Sha1;
use sha2::{Sha224, Sha256, Sha384, Sha512};
use std::io::{Read, Write};

pub fn digest(algorithm: &str, data: &[u8]) -> Result<Vec<u8>> {
    let alg = algorithm.to_ascii_uppercase().replace('-', "");
    Ok(match alg.as_str() {
        "MD5" => md5::Md5::digest(data).to_vec(),
        "SHA1" => Sha1::digest(data).to_vec(),
        "SHA224" => Sha224::digest(data).to_vec(),
        "SHA256" => Sha256::digest(data).to_vec(),
        "SHA384" => Sha384::digest(data).to_vec(),
        "SHA512" => Sha512::digest(data).to_vec(),
        _ => {
            return Err(NovelaError::UnsupportedApi(format!(
                "MessageDigest {algorithm}"
            )))
        }
    })
}

pub fn hmac(algorithm: &str, key: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    let alg = algorithm.to_ascii_uppercase().replace('-', "");
    macro_rules! run {
        ($t:ty) => {{
            let mut mac = <Hmac<$t>>::new_from_slice(key)
                .map_err(|e| NovelaError::ParseRule(e.to_string()))?;
            mac.update(data);
            mac.finalize().into_bytes().to_vec()
        }};
    }
    Ok(match alg.as_str() {
        "HMACMD5" => run!(md5::Md5),
        "HMACSHA1" => run!(Sha1),
        "HMACSHA224" => run!(Sha224),
        "HMACSHA256" => run!(Sha256),
        "HMACSHA384" => run!(Sha384),
        "HMACSHA512" => run!(Sha512),
        _ => return Err(NovelaError::UnsupportedApi(format!("Mac {algorithm}"))),
    })
}

/// Java Cipher transformations used by sources: AES/DES/DESede with ECB/CBC/GCM.
pub fn cipher_crypt(
    transformation: &str,
    encrypt: bool,
    key: &[u8],
    iv: &[u8],
    data: &[u8],
) -> Result<Vec<u8>> {
    let parts: Vec<String> = transformation
        .split('/')
        .map(|s| s.trim().to_ascii_uppercase())
        .collect();
    let alg = parts.first().map(String::as_str).unwrap_or("AES");
    let mode = parts.get(1).map(String::as_str).unwrap_or("ECB");
    if mode == "GCM" {
        if alg != "AES" {
            return Err(NovelaError::UnsupportedApi(transformation.into()));
        }
        return match key.len() {
            32 => {
                let cipher = Aes256Gcm::new_from_slice(key)
                    .map_err(|_| NovelaError::ParseRule("bad AES-GCM key".into()))?;
                let mut nonce_bytes = [0u8; 12];
                let n = iv.len().min(12);
                nonce_bytes[..n].copy_from_slice(&iv[..n]);
                let nonce = Nonce::try_from(&nonce_bytes[..])
                    .map_err(|_| NovelaError::ParseRule("invalid GCM nonce".into()))?;
                if encrypt {
                    cipher.encrypt(&nonce, data)
                } else {
                    cipher.decrypt(&nonce, data)
                }
                .map_err(|_| NovelaError::ParseRule("AES-GCM failed".into()))
            }
            16 => {
                let cipher = aes_gcm::Aes128Gcm::new_from_slice(key)
                    .map_err(|_| NovelaError::ParseRule("bad AES-GCM key".into()))?;
                let mut nonce_bytes = [0u8; 12];
                let n = iv.len().min(12);
                nonce_bytes[..n].copy_from_slice(&iv[..n]);
                let nonce = aes_gcm::Nonce::try_from(&nonce_bytes[..])
                    .map_err(|_| NovelaError::ParseRule("invalid GCM nonce".into()))?;
                if encrypt {
                    cipher.encrypt(&nonce, data)
                } else {
                    cipher.decrypt(&nonce, data)
                }
                .map_err(|_| NovelaError::ParseRule("AES-GCM failed".into()))
            }
            _ => Err(NovelaError::ParseRule(
                "AES-GCM key must be 16/32 bytes".into(),
            )),
        };
    }
    macro_rules! crypt {
        ($cipher:ty, $key_len:expr, $iv_len:expr) => {{
            if key.len() != $key_len {
                return Err(NovelaError::ParseRule(format!(
                    "{alg} key must be {} bytes, got {}",
                    $key_len,
                    key.len()
                )));
            }
            match mode {
                "ECB" => {
                    if encrypt {
                        EcbEncryptor::<$cipher>::new_from_slice(key)
                            .map_err(|e| NovelaError::ParseRule(e.to_string()))?
                            .encrypt_padded_vec::<Pkcs7>(data)
                    } else {
                        EcbDecryptor::<$cipher>::new_from_slice(key)
                            .map_err(|e| NovelaError::ParseRule(e.to_string()))?
                            .decrypt_padded_vec::<Pkcs7>(data)
                            .map_err(|e| NovelaError::ParseRule(e.to_string()))?
                    }
                }
                "CBC" => {
                    if iv.len() != $iv_len {
                        return Err(NovelaError::ParseRule(format!(
                            "{alg}/CBC IV must be {} bytes",
                            $iv_len
                        )));
                    }
                    if encrypt {
                        CbcEncryptor::<$cipher>::new_from_slices(key, iv)
                            .map_err(|e| NovelaError::ParseRule(e.to_string()))?
                            .encrypt_padded_vec::<Pkcs7>(data)
                    } else {
                        CbcDecryptor::<$cipher>::new_from_slices(key, iv)
                            .map_err(|e| NovelaError::ParseRule(e.to_string()))?
                            .decrypt_padded_vec::<Pkcs7>(data)
                            .map_err(|e| NovelaError::ParseRule(e.to_string()))?
                    }
                }
                _ => return Err(NovelaError::UnsupportedApi(transformation.into())),
            }
        }};
    }
    Ok(match (alg, key.len()) {
        ("AES", 16) => crypt!(Aes128, 16, 16),
        ("AES", 24) => crypt!(Aes192, 24, 16),
        ("AES", 32) => crypt!(Aes256, 32, 16),
        ("DES", 8) => crypt!(Des, 8, 8),
        ("DESEDE" | "3DES" | "TRIPLEDES", 24) => crypt!(TdesEde3, 24, 8),
        _ => {
            return Err(NovelaError::UnsupportedApi(format!(
                "Cipher {transformation} key {} bytes",
                key.len()
            )))
        }
    })
}

pub fn gzip(data: &[u8], compress: bool) -> Result<Vec<u8>> {
    if compress {
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(data)
            .map_err(|e| NovelaError::ParseRule(e.to_string()))?;
        enc.finish()
            .map_err(|e| NovelaError::ParseRule(e.to_string()))
    } else {
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(data)
            .read_to_end(&mut out)
            .map_err(|e| NovelaError::ParseRule(e.to_string()))?;
        Ok(out)
    }
}

pub fn zlib(data: &[u8], compress: bool) -> Result<Vec<u8>> {
    if compress {
        let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(data)
            .map_err(|e| NovelaError::ParseRule(e.to_string()))?;
        enc.finish()
            .map_err(|e| NovelaError::ParseRule(e.to_string()))
    } else {
        let mut out = Vec::new();
        flate2::read::ZlibDecoder::new(data)
            .read_to_end(&mut out)
            .map_err(|e| NovelaError::ParseRule(e.to_string()))?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aes_gcm::aead::Aead;

    #[test]
    fn nvs1_round_trip_with_fake_key() {
        // Fake test-only key, generated for this fixture; not a real source key.
        let key = [7u8; 32];
        let nonce = [3u8; 12];
        let cipher = Aes256Gcm::new_from_slice(&key).unwrap();
        let ct = cipher
            .encrypt(
                &Nonce::try_from(&nonce[..]).unwrap(),
                b"https://example.com/search".as_ref(),
            )
            .unwrap();
        let mut raw = b"NVS1".to_vec();
        raw.extend_from_slice(&nonce);
        raw.extend_from_slice(&ct);
        let text = format!("NVS1:{}", STANDARD.encode(raw));
        let plain = decrypt_nvs1_text(&text, &hex::encode(key)).unwrap();
        assert_eq!(plain.as_deref(), Some("https://example.com/search"));
    }
}
