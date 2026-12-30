//! Platform-independent parsing for persisted media path strings.
//!
//! This module is deliberately lexical: it never opens files and never treats
//! normalization as proof of filesystem containment. SafeFs must resolve a
//! parsed path against an approved directory before any file operation.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathFlavor {
    Posix,
    Windows,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedMediaPath {
    ProjectRelative(String),
    ExternalAbsolute { flavor: PathFlavor, path: String },
}

fn invalid_path() -> crate::CoreError {
    crate::CoreError::InvalidCommand("invalid or unsupported media path syntax".into())
}

fn has_control(value: &str) -> bool {
    value.chars().any(char::is_control)
}

/// Normalize a project-managed relative path using portable separators.
/// Parent traversal, rooted paths, drive prefixes, ADS syntax, and Windows
/// device names are rejected on every host OS.
pub fn normalize_project_relative(value: &str) -> crate::Result<String> {
    if value.is_empty() || value.len() > 4096 || has_control(value) || value.contains(':') {
        return Err(invalid_path());
    }
    if value.starts_with('/') || value.starts_with('\\') {
        return Err(invalid_path());
    }
    let mut parts = Vec::new();
    for part in value.split(['/', '\\']) {
        match part {
            "" | "." => continue,
            ".." => return Err(invalid_path()),
            segment => {
                if segment.ends_with('.')
                    || segment.ends_with(' ')
                    || is_windows_device_name(segment)
                {
                    return Err(invalid_path());
                }
                parts.push(segment);
            }
        }
    }
    if parts.is_empty() {
        return Err(invalid_path());
    }
    Ok(parts.join("/"))
}

fn is_windows_device_name(segment: &str) -> bool {
    let stem = segment
        .split('.')
        .next()
        .unwrap_or(segment)
        .to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}

/// Classify a fully-qualified path without interpreting it using the host OS.
/// Windows drive-relative paths (for example C:clip.mov) and device namespace
/// paths are rejected. Returned strings retain their original path flavor.
pub fn parse_external_absolute(value: &str) -> crate::Result<ParsedMediaPath> {
    if value.is_empty() || value.len() > 4096 || has_control(value) {
        return Err(invalid_path());
    }

    let bytes = value.as_bytes();
    if value.starts_with("\\\\?\\") || value.starts_with("\\\\.\\") {
        return Err(invalid_path());
    }

    let is_drive_absolute = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    let is_unc = value.starts_with("\\\\") || value.starts_with("//");
    if is_drive_absolute || is_unc {
        if is_unc {
            let components: Vec<_> = value[2..]
                .split(['/', '\\'])
                .filter(|part| !part.is_empty())
                .collect();
            if components.len() < 2 {
                return Err(invalid_path());
            }
        }
        return Ok(ParsedMediaPath::ExternalAbsolute {
            flavor: PathFlavor::Windows,
            path: value.to_owned(),
        });
    }

    if value.starts_with('/') {
        return Ok(ParsedMediaPath::ExternalAbsolute {
            flavor: PathFlavor::Posix,
            path: value.to_owned(),
        });
    }

    Err(invalid_path())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_project_paths_normalize_both_separator_styles() {
        assert_eq!(
            normalize_project_relative("Media\\\\Camera\\clip.mov").unwrap(),
            "Media/Camera/clip.mov"
        );
        assert_eq!(
            normalize_project_relative("./Media//clip.mov").unwrap(),
            "Media/clip.mov"
        );
        assert_eq!(
            normalize_project_relative("素材/clip.mov").unwrap(),
            "素材/clip.mov"
        );
    }

    #[test]
    fn portable_project_paths_reject_escape_and_windows_special_names() {
        for path in [
            "../clip.mov",
            "Media/../../clip.mov",
            "/root/clip.mov",
            "\\\\server\\share\\clip.mov",
            "C:\\clip.mov",
            "Media/NUL.txt",
            "Media/name. ",
            "Media/file:stream",
        ] {
            assert!(
                normalize_project_relative(path).is_err(),
                "accepted {path:?}"
            );
        }
    }

    #[test]
    fn project_path_normalization_preserves_case_and_unicode() {
        assert_eq!(
            normalize_project_relative("素材/CameraA/Клип.mov").unwrap(),
            "素材/CameraA/Клип.mov"
        );
        assert_eq!(
            normalize_project_relative("Media/clip.mov").unwrap(),
            "Media/clip.mov"
        );
        assert_eq!(
            normalize_project_relative("media/clip.mov").unwrap(),
            "media/clip.mov"
        );
    }

    #[test]
    fn external_paths_reject_malformed_unc_and_device_namespaces() {
        for path in [
            "\\\\server",
            "\\\\server\\",
            "//server",
            "\\\\?\\C:\\clip.mov",
            "\\\\.\\PhysicalDrive0",
            "C:relative\\clip.mov",
            "relative\\clip.mov",
            "",
        ] {
            assert!(
                parse_external_absolute(path).is_err(),
                "accepted malformed external path {path:?}"
            );
        }
    }

    #[test]
    fn external_paths_keep_their_original_platform_flavor() {
        assert_eq!(
            parse_external_absolute("C:\\Media\\clip.mov").unwrap(),
            ParsedMediaPath::ExternalAbsolute {
                flavor: PathFlavor::Windows,
                path: "C:\\Media\\clip.mov".into()
            }
        );
        assert_eq!(
            parse_external_absolute("\\\\server\\share\\clip.mov").unwrap(),
            ParsedMediaPath::ExternalAbsolute {
                flavor: PathFlavor::Windows,
                path: "\\\\server\\share\\clip.mov".into()
            }
        );
        assert_eq!(
            parse_external_absolute("/mnt/media/clip.mov").unwrap(),
            ParsedMediaPath::ExternalAbsolute {
                flavor: PathFlavor::Posix,
                path: "/mnt/media/clip.mov".into()
            }
        );
        assert!(parse_external_absolute("C:clip.mov").is_err());
        assert!(parse_external_absolute("\\\\?\\C:\\clip.mov").is_err());
        assert!(parse_external_absolute("relative/clip.mov").is_err());
    }
}
