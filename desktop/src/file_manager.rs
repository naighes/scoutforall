//! A file shown where it is, in the file manager of the system: chosen in
//! the Finder or in Explorer; on Linux, where no way of choosing it works
//! everywhere, its folder opened. The folder of the videos of an archive is
//! hidden: this is how to get to them.

use {crate::strings::Strings, std::path::Path};

/// What showing a file is called on this system.
pub fn label(s: &Strings) -> &'static str {
    match (cfg!(target_os = "macos"), cfg!(windows)) {
        (true, _) => s.show_in_finder,
        (_, true) => s.show_in_explorer,
        _ => s.show_in_folder,
    }
}

/// `path` shown in the file manager; not waited for.
pub fn show(path: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    return started(std::process::Command::new("open").arg("-R").arg(path));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Explorer reads its own command line: the quotes only around the
        // path, as written here
        return started(std::process::Command::new("explorer").raw_arg(selected(path)));
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    open::that_detached(path.parent().unwrap_or(path))
}

/// Waited for on another thread, not to leave it behind once over.
#[cfg(any(target_os = "macos", windows))]
fn started(command: &mut std::process::Command) -> std::io::Result<()> {
    let mut child = command.spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// The argument of Explorer choosing `path`: it knows only `\\`.
#[cfg(any(windows, test))]
fn selected(path: &Path) -> String {
    format!("/select,\"{}\"", path.to_string_lossy().replace('/', "\\"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_chosen_by_explorer() {
        assert_eq!(
            selected(Path::new("C:\\Archive\\.videos/my match, 1.mp4")),
            "/select,\"C:\\Archive\\.videos\\my match, 1.mp4\""
        );
    }
}
