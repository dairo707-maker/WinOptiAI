//! Motor de almacenamiento nativo para WinOptiAI (Hito M2 completo).

pub mod duplicate_finder;
pub mod junk_scanner;
pub mod onedrive_optimizer;
pub mod orphan_hunter;
pub mod program_guard;
pub mod tree_analyzer;

pub type ProgressCallback<'a> = &'a dyn Fn(u8, &str);

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use thiserror::Error;
use winopti_core::safety_guard::is_protected_path;
use winopti_win32::is_cloud_only_file;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("Ruta protegida del sistema o interna: {0}")]
    ProtectedPath(String),
    #[error("Archivo solo en nube (OneDrive): nunca se hidrata ({0})")]
    CloudOnly(String),
    #[error("Error de E/S leyendo archivo: {0}")]
    Io(#[from] std::io::Error),
}

/// Calcula el hash BLAKE3 nativo (SIMD) de un archivo local seguro.
pub fn hash_file_blake3(path: &Path) -> Result<String, StorageError> {
    if is_protected_path(path, false) {
        return Err(StorageError::ProtectedPath(path.display().to_string()));
    }
    if is_cloud_only_file(path) {
        return Err(StorageError::CloudOnly(path.display().to_string()));
    }
    let file = File::open(path)?;
    let mut reader = BufReader::with_capacity(1024 * 1024, file);
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::tempdir;

    #[test]
    fn blake3_hash_is_deterministic_and_blocks_windows_system() {
        let dir = tempdir().unwrap();
        let fp = dir.path().join("data.bin");
        let mut f = File::create(&fp).unwrap();
        f.write_all(b"WinOptiAI-BLAKE3-Test").unwrap();
        drop(f);

        let h1 = hash_file_blake3(&fp).unwrap();
        let h2 = hash_file_blake3(&fp).unwrap();
        assert_eq!(h1, h2);
        assert_eq!(h1.len(), 64);

        let err = hash_file_blake3(Path::new(r"C:\Windows\System32\notepad.exe")).unwrap_err();
        assert!(matches!(err, StorageError::ProtectedPath(_)));
    }
}
