//! Collection notices for the shared model (P-D9). The full text lives here, on the client only;
//! a record and the wire carry the notice id and the SHA-256 of its text, so the cloud can tell
//! which notice a user was shown without storing or receiving the text itself.
//!
//! The cloud keeps the same registry as id and hash (`cloud/internal/learn`, `KnownNotices`): a
//! new notice gets a new id here and there, the old ones stay listed so earlier records still
//! upload. Never edit a published notice text: its hash would change and the cloud would refuse it.

/// One collection notice: a short stable id and the text the user read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Notice {
    pub id: &'static str,
    pub text: &'static str,
}

impl Notice {
    /// SHA-256 of the text, 64 lowercase hex digits.
    pub fn sha256(&self) -> String {
        sha256_hex(self.text.as_bytes())
    }
}

/// The notice the app shows today.
pub const CURRENT: Notice = Notice {
    id: "learn-notice-2026-11-27",
    text: "ViaForm learns from the parts it generates. When sharing is on, each generation sends \
its brief, settings, smoothing, result figures, geometry fingerprint and counts, judge scores, \
verdict and measurement id to the common model on the ViaForm cloud. Labels, file paths, meshes \
and judge explanations stay on this device. Mark a generation local only to keep it out of every \
export.",
};

/// Every notice ever shown, oldest first.
pub const NOTICES: &[Notice] = &[CURRENT];

/// Longest notice id the cloud takes, in bytes.
pub const MAX_NOTICE_ID_LEN: usize = 64;

/// The registered notice with this id.
pub fn find(id: &str) -> Option<&'static Notice> {
    NOTICES.iter().find(|n| n.id == id)
}

/// Whether `id` has the form of a notice id: `[a-z0-9._-]{1,64}`.
pub fn valid_notice_id(id: &str) -> bool {
    (1..=MAX_NOTICE_ID_LEN).contains(&id.len()) && id.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-'))
}

/// SHA-256 of `data` as 64 lowercase hex digits (FIPS 180-4), small enough to keep the crate free
/// of dependencies.
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3,
        0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
        0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
        0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64).wrapping_mul(8)).to_be_bytes());
    for block in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, word) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *x = x.wrapping_add(y);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_known_vectors() {
        assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        assert_eq!(sha256_hex(&vec![b'a'; 1_000_000]), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
    }

    /// The cloud pins this hash (`cloud/internal/learn`, `KnownNotices`): editing the text of a
    /// published notice breaks every upload under it.
    #[test]
    fn current_notice_is_registered_and_pinned() {
        assert!(valid_notice_id(CURRENT.id));
        assert_eq!(find(CURRENT.id), Some(&CURRENT));
        assert_eq!(CURRENT.sha256(), "c0a9f038c9eca66a415ac0bb164959f527786d26633cac4ef3c09c8fc81eafed");
    }

    #[test]
    fn notice_ids_are_short_and_plain() {
        assert!(valid_notice_id("learn-notice-2026-11-27"));
        assert!(!valid_notice_id(""));
        assert!(!valid_notice_id(&"n".repeat(MAX_NOTICE_ID_LEN + 1)));
        assert!(!valid_notice_id("Has Space"));
        assert!(!valid_notice_id(CURRENT.text));
        let mut ids: Vec<_> = NOTICES.iter().map(|n| n.id).collect();
        ids.dedup();
        assert_eq!(ids.len(), NOTICES.len(), "notice ids are unique");
    }
}
