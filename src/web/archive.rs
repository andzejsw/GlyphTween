//! Small ZIP32 writer for our fixed ASCII paths. No directory entries, extra
//! fields, file permissions or wall clock timestamps vary between builds.
use crate::Error;
use flate2::{Compression, read::DeflateEncoder};
use std::io::Read;

const ZIP_LIMIT: usize = 32 * 1024 * 1024;
const CONTENT_LIMIT: usize = 64 * 1024 * 1024;

pub(super) fn limit() -> Error {
    Error::invalid(
        "BUNDLE_LIMIT",
        "Bundles allow 64 MiB uncompressed and 32 MiB zipped. Reduce fps, duration or artwork complexity.",
    )
}

#[derive(Default)]
pub(super) struct Archive {
    bytes: Vec<u8>,
    directory: Vec<u8>,
    entries: u16,
    uncompressed: usize,
}

impl Archive {
    pub fn remaining(&self) -> usize {
        CONTENT_LIMIT - self.uncompressed
    }

    pub fn add(&mut self, path: &str, data: &str) -> Result<(), Error> {
        if data.len() > self.remaining() {
            return Err(limit());
        }
        let name_len = u16::try_from(path.len()).map_err(|_| limit())?;
        self.entries = self.entries.checked_add(1).ok_or_else(limit)?;
        self.uncompressed += data.len();
        let offset = self.bytes.len();
        // Reserve both file headers, both names and the 22-byte end record.
        let available = ZIP_LIMIT
            .checked_sub(offset + self.directory.len() + 30 + 46 + 2 * path.len() + 22)
            .ok_or_else(limit)?;

        self.bytes.extend(b"PK\x03\x04");
        // Version 2.0, flags, raw DEFLATE, 00:00 on 1980-01-01.
        self.bytes.extend([20, 0, 0, 0, 8, 0, 0, 0, 33, 0]);
        self.bytes
            .extend(crc32fast::hash(data.as_bytes()).to_le_bytes());
        let patch = self.bytes.len();
        self.bytes.extend([0; 4]);
        self.bytes.extend((data.len() as u32).to_le_bytes());
        self.bytes.extend(name_len.to_le_bytes());
        self.bytes.extend([0; 2]);
        self.bytes.extend(path.as_bytes());

        // Compress directly into the final buffer. Never allocate a second
        // full sheet or a second archive to measure the compressed size.
        let size = DeflateEncoder::new(data.as_bytes(), Compression::fast())
            .take(available as u64 + 1)
            .read_to_end(&mut self.bytes)
            .map_err(|e| Error::invalid("ZIP_ERROR", e.to_string()))?;
        if size > available {
            return Err(limit());
        }
        self.bytes[patch..patch + 4].copy_from_slice(&(size as u32).to_le_bytes());
        self.directory.extend(b"PK\x01\x02");
        self.directory.extend([20, 0]);
        self.directory.extend(&self.bytes[offset + 4..offset + 30]);
        self.directory.extend([0; 10]);
        self.directory.extend((offset as u32).to_le_bytes());
        self.directory.extend(path.as_bytes());
        Ok(())
    }

    pub fn finish(mut self) -> Vec<u8> {
        let offset = self.bytes.len() as u32;
        let size = self.directory.len() as u32;
        self.bytes.extend(self.directory);
        self.bytes.extend(b"PK\x05\x06");
        self.bytes.extend([0; 4]);
        self.bytes.extend(self.entries.to_le_bytes());
        self.bytes.extend(self.entries.to_le_bytes());
        self.bytes.extend(size.to_le_bytes());
        self.bytes.extend(offset.to_le_bytes());
        self.bytes.extend([0; 2]);
        self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_include_earlier_files_and_the_central_directory() {
        let mut archive = Archive {
            uncompressed: CONTENT_LIMIT - 1,
            ..Archive::default()
        };
        archive.add("a", "x").unwrap();
        assert_eq!(archive.add("b", "y").unwrap_err().code, "BUNDLE_LIMIT");

        // Even a single byte needs room for headers, names and the end record.
        let mut archive = Archive {
            bytes: vec![0; ZIP_LIMIT - 99],
            ..Archive::default()
        };
        assert_eq!(archive.add("a", "x").unwrap_err().code, "BUNDLE_LIMIT");
    }
}
