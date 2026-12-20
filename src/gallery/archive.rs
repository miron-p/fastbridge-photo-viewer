//! ZIP32 store-only archives of pre-compressed JPEGs. Parts are independent.
use std::fs::File;
use std::io::{self, Seek, Write};
use std::path::Path;

fn crc(bytes: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        std::array::from_fn(|i| {
            (0..8).fold(i as u32, |c, _| {
                (c >> 1) ^ if c & 1 == 1 { 0xedb88320 } else { 0 }
            })
        })
    });
    !bytes
        .iter()
        .fold(!0u32, |c, &b| (c >> 8) ^ t[((c as u8) ^ b) as usize])
}
fn words(out: &mut impl Write, values: &[u16]) -> io::Result<()> {
    for n in values {
        out.write_all(&n.to_le_bytes())?
    }
    Ok(())
}
fn longs(out: &mut impl Write, values: &[u32]) -> io::Result<()> {
    for n in values {
        out.write_all(&n.to_le_bytes())?
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Parts {
    file: Option<File>,
    directory: Vec<u8>,
    count: u16,
    pub names: Vec<String>,
}
impl Parts {
    pub fn add(&mut self, root: &Path, name: &str, data: &[u8], limit: u64) -> io::Result<()> {
        let len = u32::try_from(data.len()).map_err(io::Error::other)?;
        if let Some(f) = &mut self.file
            && f.stream_position()? + data.len() as u64 + self.directory.len() as u64 + 256 > limit
        {
            self.finish()?;
        }
        if self.file.is_none() {
            let part = format!("Photos-{:02}.zip", self.names.len() + 1);
            self.file = Some(File::create_new(root.join(&part))?);
            self.names.push(part);
        }
        let f = self.file.as_mut().unwrap();
        let offset = f.stream_position()? as u32;
        let mut header = Vec::new();
        words(&mut header, &[20, 0, 0, 0, 33])?;
        longs(&mut header, &[crc(data), len, len])?;
        words(&mut header, &[name.len() as u16, 0])?;
        longs(f, &[0x04034b50])?;
        f.write_all(&header)?;
        f.write_all(name.as_bytes())?;
        f.write_all(data)?;
        let d = &mut self.directory;
        longs(d, &[0x02014b50])?;
        words(d, &[20])?;
        d.write_all(&header)?;
        words(d, &[0, 0, 0])?;
        longs(d, &[0, offset])?;
        d.write_all(name.as_bytes())?;
        self.count += 1;
        Ok(())
    }
    pub fn finish(&mut self) -> io::Result<()> {
        if let Some(mut f) = self.file.take() {
            let offset = f.stream_position()? as u32;
            f.write_all(&self.directory)?;
            longs(&mut f, &[0x06054b50])?;
            words(&mut f, &[0, 0, self.count, self.count])?;
            longs(&mut f, &[self.directory.len() as u32, offset])?;
            words(&mut f, &[0])?;
            f.sync_all()?;
            self.count = 0;
            self.directory.clear();
        }
        Ok(())
    }
}
#[test]
fn standard_crc() {
    assert_eq!(crc(b"123456789"), 0xcbf43926);
}
