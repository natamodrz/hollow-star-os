//! Reads single bits. Behind the end there are only zeros.

pub struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    /// The next 32 bits.
    pub fn peek(&self) -> u32 {
        let byte = self.at / 8;
        let mut window = [0; 8];
        match self.data.get(byte..byte + 8) {
            Some(data) => window.copy_from_slice(data),
            None => {
                let rest = self.data.get(byte..).unwrap_or(&[]);
                window[..rest.len()].copy_from_slice(rest);
            }
        }
        (u64::from_be_bytes(window) << (self.at % 8) >> 32) as u32
    }

    pub fn skip(&mut self, count: usize) {
        self.at += count;
    }

    /// At most 31 bits.
    pub fn read(&mut self, count: u32) -> u32 {
        let value = (u64::from(self.peek()) >> (32 - count)) as u32;
        self.at += count as usize;
        value
    }

    pub fn flag(&mut self) -> bool {
        self.read(1) == 1
    }

    /// Goes on at the next whole byte.
    pub fn align(&mut self) {
        self.at = self.at.next_multiple_of(8);
    }

    /// Whether more was read than there is.
    pub fn is_past_end(&self) -> bool {
        self.at > self.data.len() * 8
    }

    /// Reads a code from a table of `codes`.
    pub fn symbol(&mut self, codes: &[u32]) -> usize {
        // Codes have at most 19 bits. Where symbols need nine bits, the codes are shorter.
        let (symbols, low) = match codes.len() {
            257.. => (0x1FF, 0x3FFF),
            _ => (0xFF, 0x1FFF),
        };
        let window = self.peek() | low;
        let place = codes.partition_point(|code| code & !low <= window);
        let code = codes[place.max(1) - 1];
        self.at += (code & 31) as usize;
        (code >> 5) as usize & symbols
    }
}
