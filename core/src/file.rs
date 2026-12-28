//! The small files in the app's own data folder.

use std::path::Path;
use std::{fs, io};

/// What is in the file, and nothing when there is none. An error means that it is there and that nobody knows now what
/// is in it: another program can hold it for a moment. It is no empty file then, and must not be written over.
pub fn read(file: &Path) -> io::Result<Vec<u8>> {
    match fs::read(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(vec![]),
        read => read,
    }
}

/// Written beside the real file and moved into place, so that no half of it is left when the app crashes. Nothing waits for
/// the disk: a loss of power can leave an empty file, which then counts as a damaged one. Makes its folder too.
pub fn write(file: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    let draft = file.with_extension("json.new");
    fs::write(&draft, bytes)?;
    fs::rename(&draft, file)
}

/// For a test: another program holds this file. A folder is in its place, and nobody can read that as a file, root neither:
/// for `read` that is the same. Whoever calls what comes back has the file again as it was, and knows that nobody has tried
/// to write over it.
#[cfg(test)]
pub(crate) fn held(file: &Path) -> impl FnOnce() {
    let (file, aside) = (file.to_path_buf(), file.with_extension("aside"));
    fs::rename(&file, &aside).unwrap();
    fs::create_dir(&file).unwrap();
    move || {
        assert!(!file.with_extension("json.new").exists(), "nothing is written over what nobody could read");
        fs::remove_dir(&file).unwrap();
        fs::rename(aside, file).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn what_was_written_is_there_and_no_draft_is_left() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("deep/er/kept.json");
        assert_eq!(read(&file).unwrap(), b"", "there is none");
        for text in ["one, and longer", "two"] {
            write(&file, text.as_bytes()).unwrap();
            assert_eq!(read(&file).unwrap(), text.as_bytes());
        }
        assert_eq!(names(file.parent().unwrap()), ["kept.json"]);
    }

    /// The draft cannot be written here, as when the disk is full.
    #[test]
    fn what_was_there_stays_when_the_new_one_cannot_be_written() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("kept.json");
        write(&file, b"one").unwrap();
        fs::create_dir(dir.path().join("kept.json.new")).unwrap();
        assert!(write(&file, b"two").is_err());
        assert_eq!(read(&file).unwrap(), b"one");
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_an_empty_one() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read(dir.path()).is_err(), "nobody can read a folder as a file");
    }
}
