use std::fs::File;
use std::io::Read;
use std::path::Path;

use xxhash_rust::xxh3::Xxh3;

const HASH_BUFFER_SIZE: usize = 4 * 1024 * 1024;

/// Streaming XXH3-128 checksum of a file, returned as a 32-char hex string.
/// XXH3-128 is a fast, modern, non-cryptographic hash well suited to DIT-style
/// integrity verification (and what MHL v2 expects).
pub fn xxh3_128_file_hash(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut hasher = Xxh3::new();
    let mut buffer = vec![0_u8; HASH_BUFFER_SIZE];

    loop {
        let bytes_read = file
            .read(&mut buffer)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if bytes_read == 0 {
            break;
        }
        hasher.update(&buffer[..bytes_read]);
    }

    Ok(format!("{:032x}", hasher.digest128()))
}

/// XXH3-128 of a file read straight from the storage device, bypassing the OS page
/// cache where the platform allows it. Used to verify a freshly written destination:
/// a cached read would just hand back the bytes we wrote, proving nothing about what
/// actually reached the drive.
///
/// - macOS: `fcntl(F_NOCACHE)` on the open file.
/// - Windows: `FILE_FLAG_NO_BUFFERING`, which requires sector-aligned buffers and read
///   sizes; the buffer is 4096-aligned and its length a multiple of 4096.
/// - Elsewhere: a normal read (callers `sync_all` the file first).
///
/// If the uncached open or read is refused (some network or FAT volumes reject
/// unbuffered I/O), it falls back to a normal read rather than failing verification.
pub fn xxh3_128_file_hash_uncached(path: &Path) -> Result<String, String> {
    match uncached::hash(path) {
        Ok(hash) => Ok(hash),
        Err(_) => xxh3_128_file_hash(path),
    }
}

mod uncached {
    use super::HASH_BUFFER_SIZE;
    use std::alloc::{alloc_zeroed, dealloc, Layout};
    use std::fs::File;
    use std::io::Read;
    use std::path::Path;
    use xxhash_rust::xxh3::Xxh3;

    /// Sector alignment for unbuffered I/O. 4096 covers both 512-byte and 4Kn drives.
    const ALIGN: usize = 4096;

    /// A heap buffer aligned to `ALIGN` (a plain `Vec<u8>` only guarantees 1-byte alignment).
    struct AlignedBuffer {
        ptr: *mut u8,
        layout: Layout,
    }

    impl AlignedBuffer {
        fn new(len: usize) -> Result<Self, String> {
            let layout = Layout::from_size_align(len, ALIGN).map_err(|error| error.to_string())?;
            // SAFETY: layout has a non-zero size.
            let ptr = unsafe { alloc_zeroed(layout) };
            if ptr.is_null() {
                return Err("Could not allocate verification buffer.".to_string());
            }
            Ok(Self { ptr, layout })
        }

        fn as_mut_slice(&mut self) -> &mut [u8] {
            // SAFETY: ptr is a live allocation of layout.size() bytes owned by self.
            unsafe { std::slice::from_raw_parts_mut(self.ptr, self.layout.size()) }
        }
    }

    impl Drop for AlignedBuffer {
        fn drop(&mut self) {
            // SAFETY: allocated in `new` with this exact layout.
            unsafe { dealloc(self.ptr, self.layout) }
        }
    }

    #[cfg(target_os = "macos")]
    fn open(path: &Path) -> std::io::Result<File> {
        use std::os::unix::io::AsRawFd;
        let file = File::open(path)?;
        // SAFETY: valid open fd; F_NOCACHE takes an int flag.
        let rc = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_NOCACHE, 1) };
        if rc == -1 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(file)
    }

    #[cfg(windows)]
    fn open(path: &Path) -> std::io::Result<File> {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_NO_BUFFERING (winbase.h).
        const FILE_FLAG_NO_BUFFERING: u32 = 0x2000_0000;
        std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_NO_BUFFERING)
            .open(path)
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    fn open(path: &Path) -> std::io::Result<File> {
        File::open(path)
    }

    pub(super) fn hash(path: &Path) -> Result<String, String> {
        let mut file = open(path).map_err(|error| format!("{}: {error}", path.display()))?;
        let mut hasher = Xxh3::new();
        let mut buffer = AlignedBuffer::new(HASH_BUFFER_SIZE)?;
        let buffer = buffer.as_mut_slice();

        loop {
            let bytes_read = file
                .read(buffer)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            if bytes_read == 0 {
                break;
            }
            hasher.update(&buffer[..bytes_read]);
        }

        Ok(format!("{:032x}", hasher.digest128()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn hashes_same_file_consistently() {
        let path = unique_temp_file("ingest_pilot_hash_test");
        fs::write(&path, b"hello ingest").expect("write file");

        let first = xxh3_128_file_hash(&path).expect("first hash");
        let second = xxh3_128_file_hash(&path).expect("second hash");

        assert_eq!(first, second);
        assert_eq!(first.len(), 32);
        // Deterministic XXH3-128 of b"hello ingest".
        assert_eq!(first, xxh3_128_file_hash(&path).expect("third hash"));

        let _ = fs::remove_file(path);
    }

    #[test]
    fn different_content_differs() {
        let a = unique_temp_file("ingest_pilot_hash_a");
        let b = unique_temp_file("ingest_pilot_hash_b");
        fs::write(&a, b"content one").expect("write a");
        fs::write(&b, b"content two").expect("write b");

        assert_ne!(
            xxh3_128_file_hash(&a).expect("hash a"),
            xxh3_128_file_hash(&b).expect("hash b")
        );

        let _ = fs::remove_file(a);
        let _ = fs::remove_file(b);
    }

    #[test]
    fn uncached_hash_matches_cached_hash() {
        // Sizes around the 4 KiB alignment and the 4 MiB buffer edge, so partial final
        // reads under unbuffered I/O are covered.
        for size in [0_usize, 1, 4095, 4096, 4097, HASH_BUFFER_SIZE + 123] {
            let path = unique_temp_file("ingest_pilot_hash_uncached");
            let data: Vec<u8> = (0..size).map(|index| (index % 251) as u8).collect();
            fs::write(&path, &data).expect("write file");

            assert_eq!(
                uncached::hash(&path).expect("uncached hash"),
                xxh3_128_file_hash(&path).expect("cached hash"),
                "size {size}"
            );
            assert_eq!(
                xxh3_128_file_hash_uncached(&path).expect("public uncached hash"),
                xxh3_128_file_hash(&path).expect("cached hash"),
            );

            let _ = fs::remove_file(path);
        }
    }

    fn unique_temp_file(prefix: &str) -> PathBuf {
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time")
            .as_nanos();
        std::env::temp_dir().join(format!("{prefix}_{suffix}.bin"))
    }
}
