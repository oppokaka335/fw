//! Дедупликация: свой fnv1a-64 + уникальный raw_hash в БД.
#![allow(dead_code)]

/// FNV-1a 64-bit.
pub fn fnv1a64(data: &[u8]) -> u64 {
    let mut h = 0xcbf29ce484222325;
    for b in data {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// raw_hash = hex(fnv1a64(source + "\x00" + url)).
pub fn raw_hash(source: &str, url: &str) -> String {
    let mut buf = Vec::with_capacity(source.len() + 1 + url.len());
    buf.extend_from_slice(source.as_bytes());
    buf.push(0);
    buf.extend_from_slice(url.as_bytes());
    format!("{:016x}", fnv1a64(&buf))
}

/// Простейший битовый фильтр Блума на двух хэшах (быстрая предфильтрация).
pub struct Bloom {
    bits: Vec<u64>,
    num_bits: usize,
}

impl Bloom {
    pub fn new(expected: usize) -> Self {
        let num_bits = (expected * 16).max(1024).next_power_of_two();
        Self {
            bits: vec![0u64; num_bits / 64],
            num_bits,
        }
    }

    fn idx(&self, h: u64) -> (usize, u64) {
        let i = (h as usize) & (self.num_bits - 1);
        (i / 64, 1u64 << (i % 64))
    }

    fn hash(&self, data: &[u8], seed: u64) -> u64 {
        let mut h = 0xcbf29ce484222325 ^ seed;
        for b in data {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h
    }

    /// Добавить элемент и вернуть true, если его там раньше не было.
    pub fn insert(&mut self, data: &[u8]) -> bool {
        let (i1, m1) = self.idx(self.hash(data, 0x9e3779b9));
        let (i2, m2) = self.idx(self.hash(data, 0x7f4a7c15));
        let was_set = self.bits[i1] & m1 != 0 && self.bits[i2] & m2 != 0;
        self.bits[i1] |= m1;
        self.bits[i2] |= m2;
        !was_set
    }
}
