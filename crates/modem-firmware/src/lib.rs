// SPDX-License-Identifier: GPL-2.0-or-later
//! Finds the firmware directory of the modem in this device.
//!
//! The firmware packages install to `samsung/<model>`, for example
//! `samsung/s5300`. The model comes from the device tree, which is complete
//! before the driver binds, and which the driver itself goes by.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const DEVICE_TREE: &str = "/sys/firmware/devicetree/base";
const FIRMWARE: &str = "/lib/firmware/samsung";
/// For a kernel whose device tree does not name the modem.
const DEFAULT_MODEL: &str = "s5400";

/// The directory with the firmware and configuration of the modem.
pub fn dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();

    DIR.get_or_init(|| {
        let model = find(Path::new(DEVICE_TREE));
        Path::new(FIRMWARE).join(model.as_deref().unwrap_or(DEFAULT_MODEL))
    })
}

/// The model of the first modem in or below the node `node`.
fn find(node: &Path) -> Option<String> {
    if let Some(model) = fs::read(node.join("compatible"))
        .ok()
        .and_then(|c| parse(&c))
    {
        return Some(model);
    }
    fs::read_dir(node)
        .ok()?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .find_map(|e| find(&e.path()))
}

/// The `s5300` of `samsung,s5300-modem` in a list of compatible strings.
fn parse(compatible: &[u8]) -> Option<String> {
    compatible.split(|b| *b == 0).find_map(|s| {
        let model = std::str::from_utf8(s)
            .ok()?
            .strip_prefix("samsung,")?
            .strip_suffix("-modem")?;
        let digits = model.strip_prefix('s')?;
        (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then(|| model.into())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_model() {
        assert_eq!(
            parse(b"samsung,s5300-modem\0pci144d,a5a5\0").as_deref(),
            Some("s5300")
        );
        assert_eq!(
            parse(b"samsung,s5400-modem\0pci144d,a5a5\0").as_deref(),
            Some("s5400")
        );
        assert_eq!(parse(b"google,komodo\0google,zumapro\0"), None);
        // Not a directory name
        assert_eq!(parse(b"samsung,s../../x-modem\0"), None);
        assert_eq!(parse(b"samsung,s-modem\0"), None);
        assert_eq!(parse(b""), None);
    }

    #[test]
    fn finds_the_node() {
        let root = std::env::temp_dir().join(format!("modem-firmware{}", std::process::id()));
        let node = root.join("soc@0/pcie@12100000/pcie@0/wwan@0");
        fs::create_dir_all(&node).unwrap();
        fs::write(root.join("compatible"), b"google,tegu\0google,zumapro\0").unwrap();
        assert_eq!(find(&root), None);
        fs::write(node.join("compatible"), b"samsung,s5300-modem\0").unwrap();
        assert_eq!(find(&root).as_deref(), Some("s5300"));
        fs::remove_dir_all(&root).unwrap();
    }
}
