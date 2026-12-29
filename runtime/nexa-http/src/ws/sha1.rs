//! Minimal, dependency-free, safe-Rust SHA-1 (FIPS 180-4).
//!
//! Scope (PD-25): this exists **only** to compute the `Sec-WebSocket-Accept`
//! value for the RFC 6455 handshake, which mandates SHA-1 as a nonce mixer,
//! not as a security primitive for data. It is never used for secrets,
//! signatures, integrity protection, or content addressing. Any other
//! in-tree cryptography (SHA-256, HMAC, ...) requires a separate ADR and
//! owner sign-off before it may land.
//!
//! The implementation is deliberately small, streaming-free (the WS accept
//! key is 60 bytes) and allocation-simple. Correctness is pinned by the
//! FIPS 180-4 test vectors below.

const BLOCK: usize = 64;

/// Computes the SHA-1 digest of `data`.
#[allow(clippy::many_single_char_names)]
pub(crate) fn sha1(data: &[u8]) -> [u8; 20] {
    let bit_len = (data.len() as u64).wrapping_mul(8);

    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % BLOCK != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());

    let mut h: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];

    for block in message.chunks_exact(BLOCK) {
        let mut w = [0u32; 80];
        for (index, word) in w[..16].iter_mut().enumerate() {
            *word = u32::from_be_bytes([
                block[index * 4],
                block[index * 4 + 1],
                block[index * 4 + 2],
                block[index * 4 + 3],
            ]);
        }
        for index in 16..80 {
            w[index] = (w[index - 3] ^ w[index - 8] ^ w[index - 14] ^ w[index - 16]).rotate_left(1);
        }

        let mut a = h[0];
        let mut b = h[1];
        let mut c = h[2];
        let mut d = h[3];
        let mut e = h[4];

        for (index, &word) in w.iter().enumerate() {
            let (f, k) = match index {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }

    let mut digest = [0u8; 20];
    for (index, word) in h.iter().enumerate() {
        digest[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    digest
}

#[cfg(test)]
mod tests {
    use super::sha1;

    fn hex(digest: &[u8; 20]) -> String {
        digest.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    // FIPS 180-4, example vectors.
    #[test]
    fn vector_empty() {
        assert_eq!(hex(&sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
    }

    #[test]
    fn vector_abc() {
        assert_eq!(
            hex(&sha1(b"abc")),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
    }

    #[test]
    fn vector_two_block_message() {
        // FIPS 180-4 example: message whose digest crosses the 64-byte block
        // boundary of the padded encoding.
        assert_eq!(
            hex(&sha1(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
    }

    #[test]
    fn vector_million_a() {
        // FIPS 180-4 one-million 'a' vector (multi-block).
        let input = vec![b'a'; 1_000_000];
        assert_eq!(
            hex(&sha1(&input)),
            "34aa973cd4c4daa4f61eeb2bdbad27316534016f"
        );
    }

    #[test]
    fn vector_448_bit_message() {
        // Exercises the two-padding-block path (length field does not fit in
        // the first block). FIPS 180-4 B.1-style edge: 56-byte input.
        let input = [b'a'; 56];
        assert_eq!(
            hex(&sha1(&input)),
            "c2db330f6083854c99d4b5bfb6e8f29f201be699"
        );
    }
}
