use chrono::{DateTime, Local};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MhlEntry {
    pub relative_path: String,
    pub size_bytes: u64,
    pub hash: String,
    pub verified: bool,
}

/// Write this run's checksum list to a NEW file in `root_path`.
///
/// Each run gets its own `IngestPilot_<YYYYMMDD_HHMMSS>.mhl` (plus `_2`, `_3`… if that name
/// is taken), so offloading a second card into the same project root or DIT folder never
/// overwrites the first card's hashes. Earlier runs, including a legacy `IngestPilot.mhl`
/// from older versions, are left untouched and stay verifiable.
pub fn write_mhl_file(root_path: &Path, entries: &[MhlEntry]) -> Result<PathBuf, String> {
    write_mhl_file_at(root_path, entries, Local::now())
}

fn write_mhl_file_at(
    root_path: &Path,
    entries: &[MhlEntry],
    now: DateTime<Local>,
) -> Result<PathBuf, String> {
    let created_at = now.to_rfc3339();
    let stem = format!("IngestPilot_{}", now.format("%Y%m%d_%H%M%S"));
    let mut xml = String::new();

    xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str("<media_hash_list version=\"1.0\" generator=\"Ingest Pilot\">\n");
    xml.push_str(&format!(
        "  <created_at>{}</created_at>\n",
        escape_xml(&created_at)
    ));
    xml.push_str("  <hash_algorithm>xxh3-128</hash_algorithm>\n");
    xml.push_str("  <files>\n");

    for entry in entries {
        xml.push_str("    <file>\n");
        xml.push_str(&format!(
            "      <path>{}</path>\n",
            escape_xml(&entry.relative_path)
        ));
        xml.push_str(&format!("      <size>{}</size>\n", entry.size_bytes));
        xml.push_str(&format!("      <hash>{}</hash>\n", escape_xml(&entry.hash)));
        xml.push_str(&format!("      <verified>{}</verified>\n", entry.verified));
        xml.push_str("    </file>\n");
    }

    xml.push_str("  </files>\n");
    xml.push_str("</media_hash_list>\n");

    // `create_new` so two runs finishing in the same second can never clobber each other.
    for index in 1_u32.. {
        let name = if index == 1 {
            format!("{stem}.mhl")
        } else {
            format!("{stem}_{index}.mhl")
        };
        let path = root_path.join(name);
        let mut file = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        file.write_all(xml.as_bytes())
            .and_then(|_| file.sync_all())
            .map_err(|error| format!("{}: {error}", path.display()))?;
        return Ok(path);
    }
    unreachable!("MHL filename search is unbounded");
}

fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn writes_mhl_file_with_hash_entries() {
        let workspace = unique_temp_dir("ingest_pilot_mhl_test");
        fs::create_dir_all(&workspace).expect("workspace");

        let path = write_mhl_file(
            &workspace,
            &[MhlEntry {
                relative_path: "Footage/A001.mp4".to_string(),
                size_bytes: 12,
                hash: "abc123".to_string(),
                verified: true,
            }],
        )
        .expect("mhl writes");

        let xml = fs::read_to_string(path).expect("mhl readable");
        assert!(xml.contains("<media_hash_list"));
        assert!(xml.contains("<path>Footage/A001.mp4</path>"));
        assert!(xml.contains("<hash>abc123</hash>"));

        let _ = fs::remove_dir_all(workspace);
    }

    #[test]
    fn second_run_keeps_first_runs_hashes() {
        let workspace = unique_temp_dir("ingest_pilot_mhl_two_runs");
        fs::create_dir_all(&workspace).expect("workspace");
        // A legacy single-file MHL from an older version must survive too.
        fs::write(workspace.join("IngestPilot.mhl"), "legacy").expect("legacy mhl");
        let now = Local::now();

        let entry = |path: &str, hash: &str| MhlEntry {
            relative_path: path.to_string(),
            size_bytes: 1,
            hash: hash.to_string(),
            verified: true,
        };
        // Same timestamp on purpose: the worst case for a name collision.
        let first = write_mhl_file_at(&workspace, &[entry("CardA/A001.mp4", "aaa")], now)
            .expect("first run");
        let second = write_mhl_file_at(&workspace, &[entry("CardB/B001.mp4", "bbb")], now)
            .expect("second run");

        assert_ne!(first, second);
        let first_xml = fs::read_to_string(&first).expect("first readable");
        let second_xml = fs::read_to_string(&second).expect("second readable");
        assert!(first_xml.contains("<hash>aaa</hash>"));
        assert!(second_xml.contains("<hash>bbb</hash>"));
        assert_eq!(
            fs::read_to_string(workspace.join("IngestPilot.mhl")).expect("legacy"),
            "legacy"
        );
        let stem = format!("IngestPilot_{}", now.format("%Y%m%d_%H%M%S"));
        assert_eq!(first.file_name().unwrap().to_string_lossy(), format!("{stem}.mhl"));
        assert_eq!(second.file_name().unwrap().to_string_lossy(), format!("{stem}_2.mhl"));

        let _ = fs::remove_dir_all(workspace);
    }

    fn unique_temp_dir(prefix: &str) -> PathBuf {
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time")
            .as_millis();
        std::env::temp_dir().join(format!("{prefix}_{suffix}"))
    }
}
