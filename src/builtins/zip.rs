//! Zip archives, as Compress-Archive and Expand-Archive make and read them: Deflate and its reading back, CRC-32,
//! and the zip's own headers, without a crate.

/// CRC-32 (IEEE), as zip keeps for each file.
pub fn crc32(bytes: &[u8]) -> u32 {
    crc32_more(0, bytes)
}

/// A CRC-32 carried on over more bytes: `crc32_more(crc32(a), b)` is `crc32` of a and b together.
pub fn crc32_more(crc: u32, bytes: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut table = [0u32; 256];
        for (n, slot) in table.iter_mut().enumerate() {
            let mut c = n as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            *slot = c;
        }
        table
    });
    !bytes.iter().fold(!crc, |c, b| table[((c ^ u32::from(*b)) & 0xff) as usize] ^ (c >> 8))
}

// Deflate's lengths and distances: each code's first value and its extra bits
const LENGTH_BASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LENGTH_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

/// Bits read from the low bit of each byte up, as Deflate writes them.
struct BitReader<'a> {
    data: &'a [u8],
    at: usize,
    held: u32,
    count: u32,
}

impl BitReader<'_> {
    fn bits(&mut self, n: u32) -> Result<u32, String> {
        while self.count < n {
            let byte = *self.data.get(self.at).ok_or("the compressed data ends too soon")?;
            self.at += 1;
            self.held |= u32::from(byte) << self.count;
            self.count += 8;
        }
        let value = self.held & ((1u32 << n) - 1);
        self.held = if n == 32 { 0 } else { self.held >> n };
        self.count -= n;
        Ok(value)
    }

    /// A symbol of a Huffman code, given how many codes each length has and the symbols in code order.
    fn decode(&mut self, code: &Huffman) -> Result<u16, String> {
        let (mut first, mut index, mut value) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            value |= self.bits(1)? as i32;
            let count = i32::from(code.counts[len]);
            if value - count < first {
                return Ok(code.symbols[(index + value - first) as usize]);
            }
            index += count;
            first = (first + count) << 1;
            value <<= 1;
        }
        Err("the compressed data has a code it can't read".into())
    }
}

/// A canonical Huffman code: how many codes of each length, and the symbols in code order.
struct Huffman {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Self {
        let mut counts = [0u16; 16];
        for &len in lengths {
            counts[len as usize] += 1;
        }
        counts[0] = 0;
        let mut offsets = [0u16; 16];
        for len in 1..16 {
            offsets[len] = offsets[len - 1] + counts[len - 1];
        }
        let mut symbols = vec![0u16; lengths.len()];
        for (symbol, &len) in lengths.iter().enumerate() {
            if len != 0 {
                symbols[offsets[len as usize] as usize] = symbol as u16;
                offsets[len as usize] += 1;
            }
        }
        Self { counts, symbols }
    }
}

fn fixed_codes() -> (Huffman, Huffman) {
    let mut lengths = [0u8; 288];
    lengths[..144].fill(8);
    lengths[144..256].fill(9);
    lengths[256..280].fill(7);
    lengths[280..].fill(8);
    (Huffman::new(&lengths), Huffman::new(&[5u8; 30]))
}

/// Where inflated bytes go: the last 32 KB kept to copy repeats from, the rest handed on as it fills, and no more
/// than `limit` bytes in all, so data that unpacks to far more than it should (a zip bomb) stops there.
struct Unpacked<'s> {
    window: Vec<u8>,
    total: u64,
    limit: u64,
    sink: &'s mut dyn FnMut(&[u8]) -> Result<(), String>,
}

impl Unpacked<'_> {
    const KEEP: usize = 32 * 1024;

    fn push(&mut self, byte: u8) -> Result<(), String> {
        if self.total >= self.limit {
            return Err("the compressed data holds more than it should".into());
        }
        self.window.push(byte);
        self.total += 1;
        if self.window.len() >= 4 * Self::KEEP {
            let handed = self.window.len() - Self::KEEP;
            (self.sink)(&self.window[..handed])?;
            self.window.drain(..handed);
        }
        Ok(())
    }

    /// A repeat: `len` bytes from `back` bytes before the end.
    fn repeat(&mut self, back: usize, len: usize) -> Result<(), String> {
        if back > self.window.len() {
            return Err("the compressed data reaches back before its start".into());
        }
        for _ in 0..len {
            self.push(self.window[self.window.len() - back])?;
        }
        Ok(())
    }

    fn finish(self) -> Result<u64, String> {
        (self.sink)(&self.window)?;
        Ok(self.total)
    }
}

/// Deflate's data read back (RFC 1951), whole.
#[cfg(test)]
pub fn inflate(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    inflate_into(data, u64::MAX, &mut |bytes| {
        out.extend_from_slice(bytes);
        Ok(())
    })?;
    Ok(out)
}

/// Deflate's data read back, handed on in pieces as it's read, failing past `limit` bytes; gives how many there were.
pub fn inflate_into(data: &[u8], limit: u64, sink: &mut dyn FnMut(&[u8]) -> Result<(), String>) -> Result<u64, String> {
    let mut out = Unpacked { window: Vec::new(), total: 0, limit, sink };
    let mut r = BitReader { data, at: 0, held: 0, count: 0 };
    loop {
        let last = r.bits(1)? == 1;
        match r.bits(2)? {
            0 => {
                // (Stored: from the next whole byte, its length and the length's complement)
                r.held = 0;
                r.count = 0;
                let at = r.at;
                let header = data.get(at..at + 4).ok_or("the compressed data ends too soon")?;
                let len = usize::from(u16::from_le_bytes([header[0], header[1]]));
                if u16::from_le_bytes([header[2], header[3]]) != !(len as u16) {
                    return Err("the compressed data's stored block is damaged".into());
                }
                for &byte in data.get(at + 4..at + 4 + len).ok_or("the compressed data ends too soon")? {
                    out.push(byte)?;
                }
                r.at = at + 4 + len;
            }
            1 => {
                let (lit, dist) = fixed_codes();
                codes(&mut r, &mut out, &lit, &dist)?;
            }
            2 => {
                let nlen = r.bits(5)? as usize + 257;
                let ndist = r.bits(5)? as usize + 1;
                let ncode = r.bits(4)? as usize + 4;
                const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
                let mut code_lengths = [0u8; 19];
                for &at in &ORDER[..ncode] {
                    code_lengths[at] = r.bits(3)? as u8;
                }
                let code = Huffman::new(&code_lengths);
                let mut lengths = vec![0u8; nlen + ndist];
                let mut i = 0;
                while i < nlen + ndist {
                    let symbol = r.decode(&code)?;
                    let (value, times) = match symbol {
                        0..=15 => (symbol as u8, 1),
                        16 => (*lengths.get(i.wrapping_sub(1)).ok_or("the compressed data repeats nothing")?, 3 + r.bits(2)? as usize),
                        17 => (0, 3 + r.bits(3)? as usize),
                        _ => (0, 11 + r.bits(7)? as usize),
                    };
                    if i + times > lengths.len() {
                        return Err("the compressed data's code lengths run over".into());
                    }
                    lengths[i..i + times].fill(value);
                    i += times;
                }
                codes(&mut r, &mut out, &Huffman::new(&lengths[..nlen]), &Huffman::new(&lengths[nlen..]))?;
            }
            _ => return Err("the compressed data has a block of an unknown kind".into()),
        }
        if last {
            return out.finish();
        }
    }
}

fn codes(r: &mut BitReader, out: &mut Unpacked, lit: &Huffman, dist: &Huffman) -> Result<(), String> {
    loop {
        let symbol = r.decode(lit)?;
        match symbol {
            0..=255 => out.push(symbol as u8)?,
            256 => return Ok(()),
            _ => {
                let at = usize::from(symbol - 257);
                if at >= 29 {
                    return Err("the compressed data has a length it can't read".into());
                }
                let len = usize::from(LENGTH_BASE[at]) + r.bits(u32::from(LENGTH_EXTRA[at]))? as usize;
                let d = usize::from(r.decode(dist)?);
                if d >= 30 {
                    return Err("the compressed data has a distance it can't read".into());
                }
                let back = usize::from(DIST_BASE[d]) + r.bits(u32::from(DIST_EXTRA[d]))? as usize;
                out.repeat(back, len)?;
            }
        }
    }
}

/// Bits written from the low bit of each byte up.
struct BitWriter {
    out: Vec<u8>,
    held: u64,
    count: u32,
}

impl BitWriter {
    fn put(&mut self, value: u32, n: u32) {
        self.held |= u64::from(value) << self.count;
        self.count += n;
        while self.count >= 8 {
            self.out.push(self.held as u8);
            self.held >>= 8;
            self.count -= 8;
        }
    }

    /// A Huffman code, its bits written first bit first.
    fn code(&mut self, code: u32, n: u32) {
        let reversed = code.reverse_bits() >> (32 - n);
        self.put(reversed, n);
    }

    fn literal(&mut self, byte: u16) {
        match byte {
            0..=143 => self.code(0x30 + u32::from(byte), 8),
            144..=255 => self.code(0x190 + u32::from(byte) - 144, 9),
            256..=279 => self.code(u32::from(byte) - 256, 7),
            _ => self.code(0xC0 + u32::from(byte) - 280, 8),
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.count > 0 {
            self.out.push(self.held as u8);
        }
        self.out
    }
}

/// Bytes compressed with Deflate (RFC 1951): repeats found in the last 32 KB, written with the fixed codes.
pub fn deflate(data: &[u8]) -> Vec<u8> {
    const WINDOW: usize = 32 * 1024;
    const HASH: usize = 1 << 15;
    let mut w = BitWriter { out: Vec::new(), held: 0, count: 0 };
    w.put(1, 1);
    w.put(1, 2);
    let mut head = vec![usize::MAX; HASH];
    let mut prev = vec![usize::MAX; data.len()];
    let hash = |i: usize| ((usize::from(data[i]) << 10) ^ (usize::from(data[i + 1]) << 5) ^ usize::from(data[i + 2])) & (HASH - 1);
    let mut i = 0;
    while i < data.len() {
        let (mut best_len, mut best_back) = (0, 0);
        if i + 2 < data.len() {
            let h = hash(i);
            let mut candidate = head[h];
            let mut tries = 0;
            while candidate != usize::MAX && i - candidate <= WINDOW && tries < 128 {
                let max = (data.len() - i).min(258);
                let len = (0..max).take_while(|&k| data[candidate + k] == data[i + k]).count();
                if len > best_len {
                    (best_len, best_back) = (len, i - candidate);
                    if len == max {
                        break;
                    }
                }
                candidate = prev[candidate];
                tries += 1;
            }
            prev[i] = head[h];
            head[h] = i;
        }
        if best_len >= 3 {
            let code = LENGTH_BASE.iter().rposition(|&b| usize::from(b) <= best_len).expect("3 or more");
            w.literal(257 + code as u16);
            w.put((best_len - usize::from(LENGTH_BASE[code])) as u32, u32::from(LENGTH_EXTRA[code]));
            let d = DIST_BASE.iter().rposition(|&b| usize::from(b) <= best_back).expect("1 or more");
            w.code(d as u32, 5);
            w.put((best_back - usize::from(DIST_BASE[d])) as u32, u32::from(DIST_EXTRA[d]));
            // (The bytes inside the repeat are hashed too, so later repeats can reach them)
            for (k, slot) in prev.iter_mut().enumerate().take(i + best_len).skip(i + 1) {
                if k + 2 < data.len() {
                    let h = hash(k);
                    *slot = head[h];
                    head[h] = k;
                }
            }
            i += best_len;
        } else {
            w.literal(u16::from(data[i]));
            i += 1;
        }
    }
    w.literal(256);
    w.finish()
}

/// A file or folder in a zip.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Its path in the zip, with `/` between its parts; a folder's ends with `/`
    pub name: String,
    pub data: Vec<u8>,
    /// When it was last changed, in seconds since 1970, as local time
    pub modified: i64,
}

/// A local date and time as MS-DOS keeps it in a zip: (time, date).
fn dos_time(local_secs: i64) -> (u16, u16) {
    let (days, rest) = (local_secs.div_euclid(86_400), local_secs.rem_euclid(86_400));
    let (y, m, d) = crate::value::civil_from_days(days);
    let y = y.clamp(1980, 2107);
    let time = (((rest / 3600) << 11) | ((rest % 3600 / 60) << 5) | ((rest % 60) / 2)) as u16;
    let date = (((y - 1980) << 9) as u32 | m << 5 | d) as u16;
    (time, date)
}

/// An MS-DOS date and time back as local seconds since 1970.
fn from_dos_time(time: u16, date: u16) -> i64 {
    let (y, m, d) = (i64::from(date >> 9) + 1980, i64::from((date >> 5) & 0xf).max(1), i64::from(date & 0x1f).max(1));
    // (Days since 1970, Howard Hinnant's algorithm)
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    days * 86_400 + i64::from(time >> 11) * 3600 + i64::from((time >> 5) & 0x3f) * 60 + i64::from(time & 0x1f) * 2
}

/// A zip of the entries, each compressed (or stored, when `store`); or why it can't be, when it would need Zip64 (65,535
/// entries or more, or a file or the archive of 4 GB or more), which would otherwise be written damaged.
pub fn write(entries: &[Entry], store: bool) -> Result<Vec<u8>, String> {
    let too_big = "it would hold 4 GB or more, which needs Zip64, which it can't write";
    if entries.len() >= usize::from(u16::MAX) {
        return Err(format!("it would hold {} files and folders, 65,535 or more needs Zip64, which it can't write", entries.len()));
    }
    let mut out = Vec::new();
    let mut central = Vec::new();
    for entry in entries {
        if entry.data.len() >= u32::MAX as usize || out.len() >= u32::MAX as usize {
            return Err(too_big.into());
        }
        if entry.name.len() > usize::from(u16::MAX) {
            return Err(format!("the name {}... is too long for a zip", entry.name.chars().take(40).collect::<String>()));
        }
        let folder = entry.name.ends_with('/');
        let crc = crc32(&entry.data);
        let deflated = if store || folder { None } else { Some(deflate(&entry.data)) };
        // (Kept as it is when compressing doesn't make it smaller)
        let (method, body): (u16, &[u8]) = match &deflated {
            Some(d) if d.len() < entry.data.len() => (8, d),
            _ => (0, &entry.data),
        };
        let (time, date) = dos_time(entry.modified);
        let offset = out.len() as u32;
        let name = entry.name.as_bytes();
        let mut fields = Vec::new();
        fields.extend(20u16.to_le_bytes());
        fields.extend(0x0800u16.to_le_bytes());
        fields.extend(method.to_le_bytes());
        fields.extend(time.to_le_bytes());
        fields.extend(date.to_le_bytes());
        fields.extend(crc.to_le_bytes());
        fields.extend((body.len() as u32).to_le_bytes());
        fields.extend((entry.data.len() as u32).to_le_bytes());
        fields.extend((name.len() as u16).to_le_bytes());
        fields.extend(0u16.to_le_bytes());
        out.extend(0x0403_4b50u32.to_le_bytes());
        out.extend(&fields);
        out.extend(name);
        out.extend(body);
        central.extend(0x0201_4b50u32.to_le_bytes());
        central.extend(20u16.to_le_bytes());
        central.extend(&fields);
        central.extend(0u16.to_le_bytes());
        central.extend(0u16.to_le_bytes());
        central.extend(0u16.to_le_bytes());
        central.extend((if folder { 0x10u32 } else { 0 }).to_le_bytes());
        central.extend(offset.to_le_bytes());
        central.extend(name);
    }
    if out.len() + central.len() >= u32::MAX as usize {
        return Err(too_big.into());
    }
    let start = out.len() as u32;
    out.extend(&central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0u8; 4]);
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend((central.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    Ok(out)
}

/// A file or folder a zip lists, not yet read: where its bytes are, how they're kept, and what they should be.
#[derive(Clone, Debug)]
pub struct Listed {
    pub name: String,
    pub modified: i64,
    method: u16,
    start: usize,
    packed: usize,
    /// Its size and check as the zip says them, which its bytes must match
    pub size: u64,
    crc: u32,
}

/// The files and folders a zip lists, none of them read yet.
pub fn list(zip: &[u8]) -> Result<Vec<Listed>, String> {
    let u16_at = |at: usize| zip.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or("it ends too soon");
    let u32_at = |at: usize| zip.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or("it ends too soon");
    let end = (0..zip.len().saturating_sub(21)).rev().find(|&at| u32_at(at) == Ok(0x0605_4b50)).ok_or("it isn't a zip")?;
    let count = usize::from(u16_at(end + 10)?);
    let mut at = u32_at(end + 16)? as usize;
    let mut entries = Vec::new();
    for _ in 0..count {
        if u32_at(at)? != 0x0201_4b50 {
            return Err("its list of files is damaged".into());
        }
        let method = u16_at(at + 10)?;
        let (time, date) = (u16_at(at + 12)?, u16_at(at + 14)?);
        let crc = u32_at(at + 16)?;
        let (packed, size) = (u32_at(at + 20)?, u32_at(at + 24)?);
        if packed == u32::MAX || size == u32::MAX {
            return Err("it holds files of 4 GB or more (Zip64), which it can't read".into());
        }
        let (name_len, extra_len, comment_len) = (usize::from(u16_at(at + 28)?), usize::from(u16_at(at + 30)?), usize::from(u16_at(at + 32)?));
        let local = u32_at(at + 42)? as usize;
        let name = String::from_utf8_lossy(zip.get(at + 46..at + 46 + name_len).ok_or("it ends too soon")?).replace('\\', "/");
        at += 46 + name_len + extra_len + comment_len;
        if u32_at(local)? != 0x0403_4b50 {
            return Err(format!("{name}'s header is damaged"));
        }
        let start = local + 30 + usize::from(u16_at(local + 26)?) + usize::from(u16_at(local + 28)?);
        if zip.get(start..start + packed as usize).is_none() {
            return Err("it ends too soon".into());
        }
        if !matches!(method, 0 | 8) {
            return Err(format!("{name} is compressed in a way it can't read (method {method})"));
        }
        entries.push(Listed { name, modified: from_dos_time(time, date), method, start, packed: packed as usize, size: u64::from(size), crc });
    }
    Ok(entries)
}

/// A listed file's bytes, handed on in pieces as they're read: no more than the size the zip says (so one that
/// unpacks to more, a zip bomb, stops there), and checked against the zip's size and check once all are read.
pub fn unpack(zip: &[u8], entry: &Listed, sink: &mut dyn FnMut(&[u8]) -> Result<(), String>) -> Result<(), String> {
    let body = &zip[entry.start..entry.start + entry.packed];
    let mut crc = 0;
    let mut checked = |bytes: &[u8]| {
        crc = crc32_more(crc, bytes);
        sink(bytes)
    };
    let damaged = || format!("{} is damaged (its check doesn't match)", entry.name);
    let size = match entry.method {
        0 => {
            checked(body)?;
            body.len() as u64
        }
        _ => inflate_into(body, entry.size, &mut checked).map_err(|e| if e.contains("holds more") { damaged() } else { format!("{}: {e}", entry.name) })?,
    };
    if size != entry.size || crc != entry.crc {
        return Err(damaged());
    }
    Ok(())
}

/// A zip's entries, read and uncompressed.
pub fn read(zip: &[u8]) -> Result<Vec<Entry>, String> {
    let mut entries = Vec::new();
    for listed in list(zip)? {
        let mut data = Vec::new();
        unpack(zip, &listed, &mut |bytes| {
            data.extend_from_slice(bytes);
            Ok(())
        })?;
        entries.push(Entry { name: listed.name, data, modified: listed.modified });
    }
    Ok(entries)
}

#[cfg(test)]
#[path = "zip_tests.rs"]
mod tests;
