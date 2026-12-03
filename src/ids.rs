//! ULID-подобные идентификаторы без внешних крейтов:
//! 10 символов времени (мс, base32 Crockford) + 16 случайных.

use rand::Rng;

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

pub fn new_id() -> String {
    let now_ms = crate::time::now_ms();
    let mut rng = rand::thread_rng();
    let mut buf = [0u8; 26];
    let mut v = now_ms;
    for i in (0..10).rev() {
        buf[i] = ALPHABET[(v & 31) as usize];
        v >>= 5;
    }
    for b in buf.iter_mut().skip(10) {
        *b = ALPHABET[rng.gen_range(0..32)];
    }
    String::from_utf8_lossy(&buf).into_owned()
}
