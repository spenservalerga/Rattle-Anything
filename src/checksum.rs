//! Stable lowercase SHA-256 strings for file checks and stored evidence.
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use std::fmt::Write;
use std::io::{BufRead, BufReader};
use std::path::Path;

pub fn finish(hash: Sha256) -> String {
    let mut text = String::with_capacity(64);
    for byte in hash.finalize() {
        write!(text, "{byte:02x}").expect("writing to a String");
    }
    text
}

/// Read raw bytes in bounded chunks, including for large compiler binaries.
pub fn file(path: &Path) -> Result<String> {
    let file = std::fs::File::open(path).with_context(|| format!("reading {}", path.display()))?;
    let mut input = BufReader::new(file);
    let mut hash = Sha256::new();
    loop {
        let chunk = match input.fill_buf() {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            other => other.with_context(|| format!("reading {}", path.display()))?,
        };
        let n = chunk.len();
        if n == 0 {
            break;
        }
        hash.update(chunk);
        input.consume(n);
    }
    Ok(finish(hash))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_files_keep_their_sha256_across_the_library_upgrade() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("input");
        // Reference values from an independent SHA-256 implementation.
        for (bytes, expected) in [
            (
                vec![],
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ),
            (
                b"hello\r\n\0world".to_vec(),
                "2bb8eb80b018af5e9701e9479a1da7a4ab00e3fef8b51eb9da9302a842b03170",
            ),
            (
                (0..=255u8).collect::<Vec<_>>().repeat(130),
                "5ae4be12a88744aa388045d21e18e9f8bb94fd226911d3d6d06cb9c3865893f8",
            ),
        ] {
            std::fs::write(&path, bytes).unwrap();
            assert_eq!(file(&path).unwrap(), expected);
        }
        assert!(file(&dir.path().join("missing")).is_err());
    }
}
