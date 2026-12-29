//! Portable SHA-256 folder hashes used by the skills CLI. Git tree IDs are
//! still used for transaction checks and backup integrity.
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct ContentHash(BTreeMap<String, Vec<u8>>);

impl ContentHash {
    pub fn excluded(path: &str) -> bool {
        path.split('/').any(|s| matches!(s, "metadata.json" | ".git" | "__pycache__" | "__pypackages__"))
    }

    pub fn add(&mut self, path: &str, mut bytes: Vec<u8>) {
        if Self::excluded(path) {
            return;
        }
        if !bytes.contains(&0) && bytes.contains(&b'\r') {
            let mut end = 0;
            for i in 0..bytes.len() {
                if bytes[i] != b'\r' || bytes.get(i + 1) != Some(&b'\n') {
                    bytes[end] = bytes[i];
                    end += 1;
                }
            }
            bytes.truncate(end);
        }
        self.0.insert(path.to_owned(), bytes);
    }

    pub fn finish(self) -> String {
        let mut hash = Sha256::new();
        for (path, bytes) in self.0 {
            hash.update(format!("{path}\0{}\0", bytes.len()));
            hash.update(bytes);
        }
        format!("{:x}", hash.finalize())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_skills_cli_vectors_and_preserves_binary_bytes() {
        let mut files = ContentHash::default();
        files.add("docs/b.md", b"b\r\n".to_vec());
        files.add("metadata.json", b"ignored".to_vec());
        files.add("SKILL.md", b"a\n".to_vec());
        assert_eq!(files.finish(), "b22c4d22aa319d2924312fa18fcbfedc88fa89c74dbd8f298c683e1caf7b7f24");
        let mut binary = ContentHash::default();
        binary.add("a", b"\0\r\n".to_vec());
        assert_eq!(binary.0["a"], b"\0\r\n");
    }
}
