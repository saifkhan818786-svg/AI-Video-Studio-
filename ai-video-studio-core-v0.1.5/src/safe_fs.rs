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
