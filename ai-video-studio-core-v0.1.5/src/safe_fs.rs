//! Capability-based, race-resistant access to project-managed media files.
//!
//! The project directory is opened once as a capability. All media opens are
//! then resolved relative to that directory by cap-std, rather than by joining
//! an untrusted path and checking its canonicalized result.

use cap_std::ambient_authority;
use cap_std::fs::{Dir, File};
use std::io;

/// Read-only capability for media stored beneath one project directory.
///
/// Constructing this type requires an already trusted project-root path.
/// After construction, callers cannot use it to open arbitrary absolute paths.
pub struct SafeProjectMediaRoot {
    directory: Dir,
}

impl SafeProjectMediaRoot {
    /// Open the trusted project directory as a filesystem capability.
    pub fn open(project_root: impl AsRef<std::path::Path>) -> io::Result<Self> {
        let directory = Dir::open_ambient_dir(project_root, ambient_authority())?;
        Ok(Self { directory })
    }

    /// Open a regular media file relative to the project root.
    ///
    /// Lexical validation rejects traversal and non-portable path syntax;
    /// cap-std then performs handle-relative resolution and prevents symlink
    /// traversal from escaping the opened project directory.
    pub fn open_read(&self, project_relative_path: &str) -> io::Result<File> {
        let normalized = crate::media_path::normalize_project_relative(project_relative_path)
            .map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidInput, "invalid project media path")
            })?;
        let file = self.directory.open(normalized)?;
        if !file.metadata()?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "project media path must identify a regular file",
            ));
        }
        Ok(file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn opens_project_media_relative_to_the_capability_root() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(temp.path().join("Media/Camera")).unwrap();
        std::fs::write(temp.path().join("Media/Camera/clip.mov"), b"video").unwrap();

        let root = SafeProjectMediaRoot::open(temp.path()).unwrap();
        let mut file = root.open_read("Media\\Camera\\clip.mov").unwrap();
        let mut contents = Vec::new();
        file.read_to_end(&mut contents).unwrap();
        assert_eq!(contents, b"video");
    }

    #[test]
    fn rejects_traversal_and_directories() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir(temp.path().join("Media")).unwrap();
        let root = SafeProjectMediaRoot::open(temp.path()).unwrap();

        assert_eq!(
            root.open_read("../outside.mov").err().unwrap().kind(),
            io::ErrorKind::InvalidInput
        );
        assert!(root.open_read("Media").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escape_outside_project_root() {
        use std::os::unix::fs::symlink;

        let project = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.mov"), b"outside").unwrap();
        symlink(outside.path(), project.path().join("escape")).unwrap();

        let root = SafeProjectMediaRoot::open(project.path()).unwrap();
        assert!(root.open_read("escape/secret.mov").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_target_with_trailing_separator_escape() {
        use std::os::unix::fs::symlink;

        let project = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.mov"), b"outside").unwrap();

        // The target itself ends in '/', even though the caller's path does not.
        // This guards against symlink resolvers that accidentally follow such targets.
        let target = format!(
            "../{}/",
            outside.path().file_name().unwrap().to_string_lossy()
        );
        symlink(target, project.path().join("escape")).unwrap();

        let root = SafeProjectMediaRoot::open(project.path()).unwrap();
        assert!(root.open_read("escape/secret.mov").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn permits_symlink_that_resolves_inside_project_root() {
        use std::os::unix::fs::symlink;

        let project = tempfile::tempdir().unwrap();
        std::fs::create_dir(project.path().join("Media")).unwrap();
        std::fs::write(project.path().join("Media/clip.mov"), b"inside").unwrap();
        symlink("Media", project.path().join("MediaAlias")).unwrap();

        let root = SafeProjectMediaRoot::open(project.path()).unwrap();
        let mut file = root.open_read("MediaAlias/clip.mov").unwrap();
        let mut contents = Vec::new();
        file.read_to_end(&mut contents).unwrap();
        assert_eq!(contents, b"inside");
    }
    #[cfg(windows)]
    #[test]
    fn rejects_windows_directory_symlink_escape_outside_project_root() {
        use std::os::windows::fs::symlink_dir;

        let project = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.mov"), b"outside").unwrap();
        symlink_dir(outside.path(), project.path().join("escape")).unwrap();

        let root = SafeProjectMediaRoot::open(project.path()).unwrap();
        assert!(root.open_read("escape/secret.mov").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn permits_windows_directory_symlink_that_resolves_inside_project_root() {
        use std::os::windows::fs::symlink_dir;

        let project = tempfile::tempdir().unwrap();
        std::fs::create_dir(project.path().join("Media")).unwrap();
        std::fs::write(project.path().join("Media/clip.mov"), b"inside").unwrap();
        symlink_dir("Media", project.path().join("MediaAlias")).unwrap();

        let root = SafeProjectMediaRoot::open(project.path()).unwrap();
        let mut file = root.open_read("MediaAlias/clip.mov").unwrap();
        let mut contents = Vec::new();
        file.read_to_end(&mut contents).unwrap();
        assert_eq!(contents, b"inside");
    }

    #[cfg(unix)]
    #[test]
    fn rejects_nested_symlink_escape_outside_project_root() {
        use std::os::unix::fs::symlink;

        let project = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::create_dir(project.path().join("Media")).unwrap();
        std::fs::write(outside.path().join("secret.mov"), b"outside").unwrap();
        symlink(outside.path(), project.path().join("Media/External")).unwrap();

        let root = SafeProjectMediaRoot::open(project.path()).unwrap();
        assert!(root.open_read("Media/External/secret.mov").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn rejects_nested_windows_directory_symlink_escape_outside_project_root() {
        use std::os::windows::fs::symlink_dir;

        let project = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::create_dir(project.path().join("Media")).unwrap();
        std::fs::write(outside.path().join("secret.mov"), b"outside").unwrap();
        symlink_dir(outside.path(), project.path().join("Media/External")).unwrap();

        let root = SafeProjectMediaRoot::open(project.path()).unwrap();
        assert!(root.open_read("Media/External/secret.mov").is_err());
    }
}

/// Open an explicitly selected external media file through a directory capability.
///
/// The parent directory is treated as the user's approved external root. The
/// final component is opened relative to that root, so a final symlink cannot
/// redirect the open outside the selected parent directory. The returned file
/// handle can be retained by preview/render consumers instead of reopening an
/// ambient path later.
pub fn open_external_read(path: &str) -> io::Result<File> {
    let parsed = crate::media_path::parse_external_absolute(path)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid external media path"))?;
    let crate::media_path::ParsedMediaPath::ExternalAbsolute { flavor, .. } = parsed else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "external media path must be absolute",
        ));
    };
    let host_flavor = if cfg!(windows) {
        crate::media_path::PathFlavor::Windows
    } else {
        crate::media_path::PathFlavor::Posix
    };
    if flavor != host_flavor {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "external media path belongs to a different platform",
        ));
    }

    let requested = std::path::Path::new(path);
    let parent = requested.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "external media path has no parent",
        )
    })?;
    let filename = requested.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "external media path has no file name",
        )
    })?;
    let directory = Dir::open_ambient_dir(parent, ambient_authority())?;
    let file = directory.open(filename)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "external media path must identify a regular file",
        ));
    }
    Ok(file)
}

#[cfg(unix)]
#[test]
fn external_media_open_rejects_final_symlink_escape() {
    use std::os::unix::fs::symlink;

    let selected_root = tempfile::tempdir().unwrap();
    let outside_root = tempfile::tempdir().unwrap();
    std::fs::write(outside_root.path().join("secret.mov"), b"outside").unwrap();
    symlink(
        outside_root.path().join("secret.mov"),
        selected_root.path().join("escape.mov"),
    )
    .unwrap();

    let path = selected_root.path().join("escape.mov");
    let error = open_external_read(path.to_str().unwrap()).unwrap_err();
    assert!(
        matches!(
            error.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied | io::ErrorKind::InvalidInput
        ),
        "unexpected error kind: {:?}",
        error.kind()
    );
}

#[test]
fn external_media_open_reads_regular_files_and_rejects_directories() {
    let selected_root = tempfile::tempdir().unwrap();
    let media = selected_root.path().join("clip.mov");
    std::fs::write(&media, b"video").unwrap();

    let mut file = open_external_read(media.to_str().unwrap()).unwrap();
    let mut contents = Vec::new();
    use std::io::Read;
    file.read_to_end(&mut contents).unwrap();
    assert_eq!(contents, b"video");

    assert!(open_external_read(selected_root.path().to_str().unwrap()).is_err());
}

#[cfg(windows)]
#[test]
fn external_media_open_rejects_windows_file_symlink_escape() {
    use std::os::windows::fs::symlink_file;

    let selected_root = tempfile::tempdir().unwrap();
    let outside_root = tempfile::tempdir().unwrap();
    std::fs::write(outside_root.path().join("secret.mov"), b"outside").unwrap();
    symlink_file(
        outside_root.path().join("secret.mov"),
        selected_root.path().join("escape.mov"),
    )
    .unwrap();

    let path = selected_root.path().join("escape.mov");
    assert!(open_external_read(path.to_str().unwrap()).is_err());
}

#[cfg(unix)]
#[test]
fn external_media_open_permits_symlink_target_inside_selected_parent() {
    use std::os::unix::fs::symlink;

    let selected_root = tempfile::tempdir().unwrap();
    let target = selected_root.path().join("target.mov");
    std::fs::write(&target, b"inside").unwrap();
    symlink("target.mov", selected_root.path().join("alias.mov")).unwrap();

    let path = selected_root.path().join("alias.mov");
    let mut file = open_external_read(path.to_str().unwrap()).unwrap();
    let mut contents = Vec::new();
    use std::io::Read;
    file.read_to_end(&mut contents).unwrap();
    assert_eq!(contents, b"inside");
}

#[cfg(windows)]
#[test]
fn external_media_open_permits_windows_file_symlink_inside_selected_parent() {
    use std::os::windows::fs::symlink_file;

    let selected_root = tempfile::tempdir().unwrap();
    let target = selected_root.path().join("target.mov");
    std::fs::write(&target, b"inside").unwrap();
    symlink_file("target.mov", selected_root.path().join("alias.mov")).unwrap();

    let path = selected_root.path().join("alias.mov");
    let mut file = open_external_read(path.to_str().unwrap()).unwrap();
    let mut contents = Vec::new();
    use std::io::Read;
    file.read_to_end(&mut contents).unwrap();
    assert_eq!(contents, b"inside");
}
