//! A minimal zip reader for jars: the central directory and single entries (stored or deflated).
// shortcut: no zip64, no encryption, no multi-disk archives; entries are capped at 4 MiB.

const MAX_ENTRY: usize = 4 << 20;

struct Entry {
    name: String,
    method: u16,
    compressed: usize,
    offset: usize,
}

pub struct Zip<'a> {
    data: &'a [u8],
    entries: Vec<Entry>,
}

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

impl<'a> Zip<'a> {
    pub fn open(data: &'a [u8]) -> Option<Zip<'a>> {
        // The end-of-central-directory record is in the last 64 KiB + 22 bytes.
        let from = data.len().saturating_sub(65_557);
        let eocd = (from..data.len().checked_sub(21)?).rev().find(|&i| u32_at(data, i) == Some(0x0605_4b50))?;
        let count = u16_at(data, eocd + 10)? as usize;
        let mut at = u32_at(data, eocd + 16)? as usize;
        let mut entries = Vec::with_capacity(count.min(10_000));
        for _ in 0..count {
            if u32_at(data, at)? != 0x0201_4b50 {
                break;
            }
            let method = u16_at(data, at + 10)?;
            let compressed = u32_at(data, at + 20)? as usize;
            let (n, m, k) = (u16_at(data, at + 28)? as usize, u16_at(data, at + 30)? as usize, u16_at(data, at + 32)? as usize);
            let offset = u32_at(data, at + 42)? as usize;
            let name = String::from_utf8_lossy(data.get(at + 46..at + 46 + n)?).into_owned();
            entries.push(Entry { name, method, compressed, offset });
            at += 46 + n + m + k;
        }
        Some(Zip { data, entries })
    }

    #[cfg(test)]
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.name.as_str())
    }

    pub fn contains(&self, name: &str) -> bool {
        self.entries.iter().any(|e| e.name == name)
    }

    /// The uncompressed bytes of entry `name`.
    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        let e = self.entries.iter().find(|e| e.name == name)?;
        let (n, m) = (u16_at(self.data, e.offset + 26)? as usize, u16_at(self.data, e.offset + 28)? as usize);
        let start = e.offset + 30 + n + m;
        let raw = self.data.get(start..start + e.compressed)?;
        let out = match e.method {
            0 => raw.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(raw, MAX_ENTRY).ok()?,
            _ => return None,
        };
        (out.len() <= MAX_ENTRY).then_some(out)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A zip with stored entries, built by hand.
    pub fn stored_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, body) in files {
            let offset = out.len() as u32;
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            out.extend_from_slice(&0u32.to_le_bytes()); // crc (unchecked)
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(body);
            central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            central.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&(body.len() as u32).to_le_bytes());
            central.extend_from_slice(&(body.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&[0; 12]);
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let cd_offset = out.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(central.len() as u32).to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out
    }

    #[test]
    fn reads_stored_and_deflated_entries() {
        let z = stored_zip(&[("a.txt", b"hello"), ("metainfo/zk/lang-addon.xml", b"<language-addon/>")]);
        let zip = Zip::open(&z).unwrap();
        assert_eq!(zip.names().collect::<Vec<_>>(), ["a.txt", "metainfo/zk/lang-addon.xml"]);
        assert_eq!(zip.read("a.txt").unwrap(), b"hello");
        assert!(zip.contains("metainfo/zk/lang-addon.xml") && zip.read("missing").is_none());
        // a real jar from the local Maven repository, when there is one
        let jar = std::path::Path::new(&std::env::var("HOME").unwrap_or_default())
            .join(".m2/repository/org/zkoss/zk/zul/10.3.0.1-jakarta/zul-10.3.0.1-jakarta.jar");
        if let Ok(bytes) = std::fs::read(jar) {
            let zip = Zip::open(&bytes).unwrap();
            let xsd = zip.read("metainfo/xml/zul.xsd").expect("deflated entry");
            assert!(String::from_utf8_lossy(&xsd).contains("targetNamespace"));
        }
        assert!(Zip::open(b"not a zip").is_none());
    }
}
