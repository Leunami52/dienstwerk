//! Dienstwerk 1.x on this device (ROADMAP F1). 2.0 takes over its settings and working copy as they are (same
//! folders); what stays behind is the 1.x menu entry with its icon and the program itself (a `uv tool` install).
//! Only on Linux – 1.x had no launcher elsewhere.

use std::path::{Path, PathBuf};

/// What of 1.x is still there.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Legacy {
    /// The 1.x menu entry and icon (also the older "Dienstbuch" names).
    pub launcher: Vec<PathBuf>,
    /// The folder of the `uv tool` install, if there is one.
    pub uv_tool: Option<PathBuf>,
}

impl Legacy {
    pub fn is_empty(&self) -> bool {
        self.launcher.is_empty() && self.uv_tool.is_none()
    }
}

fn data_home() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|d| d.data_dir().to_path_buf())
}

/// A menu entry written by 1.x: it starts `dienstwerk serve` (2.0's entries start the app, never `serve`).
fn is_1x_entry(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|text| {
        text.lines().any(|l| {
            l.starts_with("Exec=")
                && (l.contains("dienstwerk") || l.contains("dienstbuch"))
                && l.trim_end().ends_with(" serve")
        })
    })
}

/// Look for 1.x (empty on other platforms than Linux).
pub fn find() -> Legacy {
    if !cfg!(target_os = "linux") {
        return Legacy::default();
    }
    let Some(home) = data_home() else {
        return Legacy::default();
    };
    find_in(&home, std::env::var_os("UV_TOOL_DIR").map(PathBuf::from))
}

fn find_in(data_home: &Path, uv_tool_dir: Option<PathBuf>) -> Legacy {
    let apps = data_home.join("applications");
    let icons = data_home.join("icons/hicolor/scalable/apps");
    let mut launcher = Vec::new();
    for name in ["dienstwerk", "dienstbuch"] {
        let entry = apps.join(format!("{name}.desktop"));
        if entry.is_file() && is_1x_entry(&entry) {
            launcher.push(entry);
            let icon = icons.join(format!("{name}.svg"));
            if icon.is_file() {
                launcher.push(icon);
            }
        }
    }
    let uv = uv_tool_dir
        .unwrap_or_else(|| data_home.join("uv/tools"))
        .join("dienstwerk");
    Legacy {
        launcher,
        uv_tool: uv.is_dir().then_some(uv),
    }
}

/// Remove the 1.x menu entry and icon; returns what was removed.
pub fn remove_launcher() -> std::io::Result<Vec<PathBuf>> {
    let found = find().launcher;
    for path in &found {
        std::fs::remove_file(path)?;
    }
    if let Some(home) = data_home() {
        // best effort: menus and icon caches pick the change up at once
        for (cmd, arg) in [
            ("update-desktop-database", home.join("applications")),
            ("gtk-update-icon-cache", home.join("icons/hicolor")),
        ] {
            let _ = std::process::Command::new(cmd).arg(&arg).output();
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn finds_the_1x_launcher_and_uv_tool_but_not_2_0_entries() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        assert!(find_in(home, None).is_empty());
        // 2.0's own entries (package, test installation) are never taken for 1.x
        write(
            &home.join("applications/Dienstwerk.desktop"),
            "[Desktop Entry]\nExec=/x/dienstwerk-test\n",
        );
        write(
            &home.join("applications/dienstwerk.desktop"),
            "[Desktop Entry]\nExec=dienstwerk-app\n",
        );
        assert!(find_in(home, None).is_empty());
        // 1.x: `dienstwerk serve`, with its icon; and the uv tool
        write(
            &home.join("applications/dienstwerk.desktop"),
            "[Desktop Entry]\nExec=\"/h/.local/share/uv/tools/dienstwerk/bin/dienstwerk\" serve\n",
        );
        write(&home.join("icons/hicolor/scalable/apps/dienstwerk.svg"), "<svg/>");
        std::fs::create_dir_all(home.join("uv/tools/dienstwerk")).unwrap();
        let found = find_in(home, None);
        assert_eq!(found.launcher.len(), 2);
        assert_eq!(found.uv_tool, Some(home.join("uv/tools/dienstwerk")));
        // a different uv tool folder
        assert_eq!(find_in(home, Some(tmp.path().join("elsewhere"))).uv_tool, None);
    }
}
