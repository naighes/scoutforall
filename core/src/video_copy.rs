//! A video copied into its archive (`layout::VIDEOS`), or out of it into a
//! folder: written beside the others under a temporary name, read back and
//! compared with the original, and only then given its name. The original is
//! only read.
//!
//! One copy at a time: a new one removes what the ones cut short left.

use crate::{storage::layout, video};
use sha2::{Digest as _, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use thiserror::Error;

/// How a copy being written ends: told apart from the files of others, the
/// `.part` of a download too.
const PART_SUFFIX: &str = ".s4a.part";

const CHUNK: usize = 1 << 20;

#[derive(Debug, Error)]
pub enum CopyError {
    /// not started: the disk hasn't room for it
    #[error("not enough space: {needed} bytes needed, {free} free")]
    NoSpace { needed: u64, free: u64 },
    #[error("copy cancelled")]
    Cancelled,
    /// the copy read back isn't the original
    #[error("the copy differs from the original")]
    Mismatch,
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// What tells two files have the same content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Content {
    pub size: u64,
    /// SHA-256, in lowercase hexadecimal
    pub digest: String,
}

/// The bytes of `reader` read, and written to `writer`; `proceed` is told
/// how many so far, and cancels answering false.
fn pour(
    mut reader: impl Read,
    mut writer: impl Write,
    proceed: &mut dyn FnMut(u64) -> bool,
) -> Result<Content, CopyError> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; CHUNK];
    let mut size = 0u64;
    loop {
        if !proceed(size) {
            return Err(CopyError::Cancelled);
        }
        let read = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        let chunk = buffer.get(..read).unwrap_or_default();
        hasher.update(chunk);
        writer.write_all(chunk)?;
        size = size.saturating_add(chunk.len() as u64);
    }
    writer.flush()?;
    let digest = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok(Content { size, digest })
}

pub fn content_of(path: &Path, proceed: &mut dyn FnMut(u64) -> bool) -> Result<Content, CopyError> {
    pour(File::open(path)?, io::sink(), proceed)
}

fn videos_folder(archive_folder: &Path) -> PathBuf {
    archive_folder.join(layout::VIDEOS)
}

/// The name for the copy of a file named `name`, one any system takes, and
/// of a video (what the archive counts).
fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let cleaned = cleaned.trim_matches(['.', ' ']);
    let named = match cleaned {
        "" => "video",
        n => n,
    };
    let named = match video::is_video(Path::new(named)) {
        true => named.to_string(),
        false => format!("{named}.mp4"),
    };
    // `CON.mp4` is reserved on Windows as `CON` is: the stem gets a `_`
    match named.rsplit_once('.') {
        Some((stem, extension)) if reserved(stem) => format!("{stem}_.{extension}"),
        _ => named,
    }
}

/// A name Windows keeps for devices, whatever the case.
fn reserved(stem: &str) -> bool {
    let upper = stem.to_uppercase();
    let numbered = |prefix: &str| {
        upper
            .strip_prefix(prefix)
            .is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'9']))
    };
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT")
}

/// `name`, then `name (2)`, `name (3)`…, before the extension.
fn numbered(name: &str) -> impl Iterator<Item = String> {
    let name = safe_name(name);
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) => (stem.to_string(), format!(".{extension}")),
        None => (name.clone(), String::new()),
    };
    std::iter::once(name).chain((2u32..).map(move |n| format!("{stem} ({n}){extension}")))
}

/// The name a copy of `name` takes beside the files named `taken`: itself,
/// or the first of `name (2)`, `name (3)`… no one has.
pub fn free_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    numbered(name)
        .find(|n| !taken(n))
        .unwrap_or_else(|| safe_name(name))
}

/// The files of `folder` with the name of a copy of `name`, up to the first
/// free one.
fn namesakes(folder: &Path, name: &str) -> impl Iterator<Item = (String, PathBuf)> {
    let folder = folder.to_path_buf();
    numbered(name)
        .map(move |n| (n.clone(), folder.join(n)))
        .take_while(|(_, path)| path.symlink_metadata().is_ok())
}

/// The name of the file of `folder` with the name of a copy of `name` and
/// the content, if any.
fn same_in(
    folder: &Path,
    name: &str,
    content: &Content,
    proceed: &mut dyn FnMut(u64) -> bool,
) -> Result<Option<String>, CopyError> {
    for (candidate, path) in namesakes(folder, name) {
        let same_size = fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() == content.size);
        if same_size && content_of(&path, proceed)? == *content {
            return Ok(Some(candidate));
        }
    }
    Ok(None)
}

fn stored(name: &str) -> String {
    format!("{}/{name}", layout::VIDEOS)
}

/// Whether a copy of `name` of `size` bytes may be there already: then the
/// original is worth reading to compare them (`reusable`).
pub fn may_reuse(archive_folder: &Path, name: &str, size: u64) -> bool {
    any_of_size(&videos_folder(archive_folder), name, size)
}

/// As `may_reuse`, for a copy into `folder`, out of the archive.
pub fn any_of_size(folder: &Path, name: &str, size: u64) -> bool {
    namesakes(folder, name)
        .any(|(_, path)| fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() == size))
}

/// The path to save of the copy already in the archive with the name and
/// the content, if any.
pub fn reusable(
    archive_folder: &Path,
    name: &str,
    content: &Content,
    proceed: &mut dyn FnMut(u64) -> bool,
) -> Result<Option<String>, CopyError> {
    let there = same_in(&videos_folder(archive_folder), name, content, proceed)?;
    Ok(there.map(|n| stored(&n)))
}

/// Removes what the copies cut short left.
pub fn clean_parts(archive_folder: &Path) -> io::Result<()> {
    clean(&videos_folder(archive_folder))
}

fn clean(folder: &Path) -> io::Result<()> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(PART_SUFFIX))
        .try_for_each(|e| fs::remove_file(e.path()))
}

/// The temporary file to write a copy of `size` bytes to, `free` bytes
/// left on the disk; `finish` then gives it its name.
pub fn start(
    archive_folder: &Path,
    name: &str,
    size: u64,
    free: u64,
) -> Result<PathBuf, CopyError> {
    start_in(&videos_folder(archive_folder), name, size, free)
}

fn start_in(folder: &Path, name: &str, size: u64, free: u64) -> Result<PathBuf, CopyError> {
    clean(folder)?;
    if size > free {
        return Err(CopyError::NoSpace { needed: size, free });
    }
    fs::create_dir_all(folder)?;
    Ok(folder.join(format!("{}{PART_SUFFIX}", safe_name(name))))
}

/// The copy written to `part` read back and, the same as the original,
/// given a name no other file has: the path to save. The same content
/// already there under the name is kept instead. `part`, one of `start`, is
/// gone either way: any other file is refused, left as it is.
pub fn finish(
    archive_folder: &Path,
    part: &Path,
    name: &str,
    original: &Content,
    proceed: &mut dyn FnMut(u64) -> bool,
) -> Result<String, CopyError> {
    let ours = part.parent() == Some(videos_folder(archive_folder).as_path())
        && part.to_string_lossy().ends_with(PART_SUFFIX);
    if !ours {
        return Err(io::Error::from(io::ErrorKind::InvalidInput).into());
    }
    finish_in(
        &videos_folder(archive_folder),
        part,
        name,
        original,
        proceed,
    )
    .map(|n| stored(&n))
}

/// The name the copy written to `part` got in `folder`.
fn finish_in(
    folder: &Path,
    part: &Path,
    name: &str,
    original: &Content,
    proceed: &mut dyn FnMut(u64) -> bool,
) -> Result<String, CopyError> {
    let done = verified(folder, part, name, original, proceed);
    // renamed unless it failed or the copy was there already
    let _ = fs::remove_file(part);
    done
}

fn verified(
    folder: &Path,
    part: &Path,
    name: &str,
    original: &Content,
    proceed: &mut dyn FnMut(u64) -> bool,
) -> Result<String, CopyError> {
    // on the disk before anything counts on it
    OpenOptions::new().write(true).open(part)?.sync_all()?;
    if content_of(part, proceed)? != *original {
        return Err(CopyError::Mismatch);
    }
    if let Some(there) = same_in(folder, name, original, proceed)? {
        return Ok(there);
    }
    let free = free_name(name, |n| folder.join(n).symlink_metadata().is_ok());
    fs::rename(part, folder.join(&free))?;
    Ok(free)
}

/// Copies `source` into the archive: the path to save. `free` bytes are
/// left on the disk; `proceed` is told how many bytes of the current pass
/// (reading, copying, verifying) are done, and cancels answering false.
/// With what the original is, read to copy it.
pub fn copy(
    archive_folder: &Path,
    source: &Path,
    name: &str,
    free: u64,
    proceed: &mut dyn FnMut(u64) -> bool,
) -> Result<(String, Content), CopyError> {
    copy_to(&videos_folder(archive_folder), source, name, free, proceed)
        .map(|(n, content)| (stored(&n), content))
}

/// Copies `source` into `folder`, out of the archive, under `name`: the name
/// it has there, another when a different file has it already (`copy`
/// otherwise). With what the original is.
pub fn copy_to(
    folder: &Path,
    source: &Path,
    name: &str,
    free: u64,
    proceed: &mut dyn FnMut(u64) -> bool,
) -> Result<(String, Content), CopyError> {
    let size = fs::metadata(source)?.len();
    if any_of_size(folder, name, size) {
        let content = content_of(source, proceed)?;
        if let Some(there) = same_in(folder, name, &content, proceed)? {
            return Ok((there, content));
        }
    }
    let part = start_in(folder, name, size, free)?;
    let written = File::create(&part)
        .map_err(CopyError::from)
        .and_then(|file| pour(File::open(source)?, file, proceed));
    match written {
        Ok(original) => {
            finish_in(folder, &part, name, &original, proceed).map(|name| (name, original))
        }
        Err(e) => {
            let _ = fs::remove_file(&part);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn windows_reserved_names_get_an_underscore() {
        assert_eq!(super::safe_name("CON.mp4"), "CON_.mp4");
        assert_eq!(super::safe_name("nul"), "nul_.mp4");
        assert_eq!(super::safe_name("Com1.mov"), "Com1_.mov");
        assert_eq!(super::safe_name("LPT9.mp4"), "LPT9_.mp4");
        assert_eq!(super::safe_name("COM0.mp4"), "COM0.mp4");
        assert_eq!(super::safe_name("console.mp4"), "console.mp4");
    }

    use super::*;

    fn go(_: u64) -> bool {
        true
    }

    fn original(dir: &Path, folder: &str, name: &str, bytes: &[u8]) -> PathBuf {
        let folder = dir.join(folder);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(name), bytes).unwrap();
        folder.join(name)
    }

    fn held(archive: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(videos_folder(archive))
            .map(|all| {
                all.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    /// Copied once, reused when the same, numbered when only the name is,
    /// the originals left where they are.
    #[test]
    fn video_copied_reused_and_numbered() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("archive");
        let one = original(dir.path(), "one", "a.mp4", b"first");
        let same = original(dir.path(), "same", "a.mp4", b"first");
        let other = original(dir.path(), "other", "a.mp4", b"other");
        let copy_of = |source: &Path, free| {
            copy(&archive, source, "a.mp4", free, &mut go).map(|(path, _)| path)
        };
        assert_eq!(copy_of(&one, 5).unwrap(), ".videos/a.mp4");
        // no room needed for what is there
        assert_eq!(copy_of(&same, 0).unwrap(), ".videos/a.mp4");
        assert_eq!(copy_of(&other, 5).unwrap(), ".videos/a (2).mp4");
        assert_eq!(copy_of(&other, 0).unwrap(), ".videos/a (2).mp4");
        // the original told by the copy, made or there already
        let told = |source: &Path, free| copy(&archive, source, "a.mp4", free, &mut go).unwrap().1;
        assert_eq!(told(&one, 0), content_of(&one, &mut go).unwrap());
        assert_eq!(told(&other, 0), content_of(&other, &mut go).unwrap());
        assert_eq!(held(&archive), ["a (2).mp4", "a.mp4"]);
        assert_eq!(fs::read(archive.join(".videos/a.mp4")).unwrap(), b"first");
        assert_eq!(fs::read(&one).unwrap(), b"first");
    }

    /// Without room it doesn't start; cancelled at any pass it leaves
    /// nothing; what a copy cut short left is removed by the next one, the
    /// downloads of others kept.
    #[test]
    fn video_copy_leaves_nothing_halfway() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("archive");
        let source = original(dir.path(), "from", "a.mp4", b"first");
        assert!(matches!(
            copy(&archive, &source, "a.mp4", 4, &mut go),
            Err(CopyError::NoSpace { needed: 5, free: 4 })
        ));
        // cancelled while copying, then while verifying
        for allowed in 0..4 {
            let mut calls = 0;
            let cancelled = copy(&archive, &source, "a.mp4", 5, &mut |_| {
                calls += 1;
                calls <= allowed
            });
            assert!(matches!(cancelled, Err(CopyError::Cancelled)), "{allowed}");
            assert_eq!(held(&archive), [""; 0], "{allowed}");
        }
        original(&archive, ".videos", "b.mp4.s4a.part", b"half");
        original(&archive, ".videos", "film.part", b"download");
        copy(&archive, &source, "a.mp4", 5, &mut go).unwrap();
        assert_eq!(held(&archive), ["a.mp4", "film.part"]);
    }

    /// The bytes written by Android: given their name only when the same as
    /// the original; names no system refuses, of a video.
    #[test]
    fn video_copy_written_by_the_app_is_verified() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path();
        let content = content_of(&original(dir.path(), "from", "x", b"first"), &mut go).unwrap();
        assert_eq!(
            content.digest,
            "a7937b64b8caa58f03721bb6bacf5c78cb235febe0e70b1b84cd99541461a08e"
        );
        let written = |bytes: &[u8]| {
            let part = start(archive, "../final: 1", 5, 5).unwrap();
            fs::write(&part, bytes).unwrap();
            let done = finish(archive, &part, "../final: 1", &content, &mut go);
            assert!(!part.exists());
            done
        };
        assert!(matches!(written(b"firsT"), Err(CopyError::Mismatch)));
        assert!(matches!(written(b"firs"), Err(CopyError::Mismatch)));
        assert_eq!(held(archive), [""; 0]);
        assert_eq!(written(b"first").unwrap(), ".videos/_final_ 1.mp4");
        assert_eq!(written(b"first").unwrap(), ".videos/_final_ 1.mp4");
        assert_eq!(held(archive), ["_final_ 1.mp4"]);
        let other = original(archive, "from", "a.mp4", b"first");
        assert!(finish(archive, &other, "a.mp4", &content, &mut go).is_err());
        assert!(other.exists());
    }

    /// Out of the archive: under its name, the same file there kept, a
    /// different one left as it is; nothing left by a copy cancelled.
    #[test]
    fn video_copied_out_beside_the_files_of_others() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("out");
        let one = original(dir.path(), "one", "a.mp4", b"first");
        let other = original(dir.path(), "other", "a.mp4", b"other");
        let to = |source: &Path, free| copy_to(&folder, source, "a.mp4", free, &mut go);
        let listed = || {
            let mut names: Vec<String> = fs::read_dir(&folder)
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        };

        // what the original is, whether it was copied or there already
        let (name, content) = to(&one, 5).unwrap();
        assert_eq!(name, "a.mp4");
        assert_eq!(content.size, 5);
        assert_eq!(to(&one, 0).unwrap(), ("a.mp4".to_string(), content));
        assert!(matches!(to(&other, 4), Err(CopyError::NoSpace { .. })));
        let cancelled = copy_to(&folder, &other, "a.mp4", 5, &mut |_| false);
        assert!(matches!(cancelled, Err(CopyError::Cancelled)));
        assert_eq!(listed(), ["a.mp4"]);
        assert_eq!(to(&other, 5).unwrap().0, "a (2).mp4");
        assert_eq!(fs::read(folder.join("a.mp4")).unwrap(), b"first");
        assert_eq!(listed(), ["a (2).mp4", "a.mp4"]);
    }
}
