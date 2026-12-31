//! What the user attaches to a message: a file or a folder by its path, or something that was pasted, which is kept in
//! the app's own folder first. The agent gets the paths as text. Nothing here reads what is in a file, except a picture
//! that the window shows, and of a folder only the names in it.

use serde::Serialize;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Picture,
    Folder,
    File,
}

/// One file or folder that is attached, as the page shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Attached {
    pub path: String,
    pub name: String,
    pub kind: Kind,
    /// In bytes. A folder has none.
    pub size: Option<u64>,
}

/// The names that a picture can have here. What the window cannot draw of them is shown as a file.
const PICTURES: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "heic", "heif", "avif"];
/// A picture that is larger is not read to be shown. It can still be attached.
pub const PICTURE_MOST: u64 = 24 << 20;
/// So many bytes at the start of a file say whether it is a picture.
const START: u64 = 16;
/// What was pasted can be this large.
pub const KEEP_MOST: usize = 64 << 20;
/// What was pasted is kept this long, so that the agent that got its path can still read it.
pub const KEPT_FOR: Duration = Duration::from_secs(7 * 24 * 3600);

fn named_as_picture(path: &Path) -> bool {
    path.extension().and_then(|end| end.to_str()).is_some_and(|end| PICTURES.contains(&end.to_ascii_lowercase().as_str()))
}

/// What is at this path, if it is a file or a folder that an agent can be told of: the path is typed as text, so it has
/// to be whole, and of characters that can be typed.
pub fn describe(path: &Path) -> Option<Attached> {
    let text = path.to_str().filter(|text| path.is_absolute() && !text.chars().any(char::is_control))?;
    let about = fs::metadata(path).ok()?;
    let kind = match (about.is_dir(), about.is_file()) {
        (true, _) => Kind::Folder,
        (_, true) if named_as_picture(path) => Kind::Picture,
        (_, true) => Kind::File,
        _ => return None,
    };
    let name = path.file_name().map_or_else(|| text.to_string(), |name| name.to_string_lossy().into_owned());
    Some(Attached { path: text.to_string(), name, kind, size: about.is_file().then_some(about.len()) })
}

/// Whether a file that begins like this is a picture: PNG, JPEG, GIF, WebP, BMP, TIFF, or HEIF and AVIF.
fn is_picture(start: &[u8]) -> bool {
    let has = |at: usize, bytes: &[u8]| start.get(at..at + bytes.len()) == Some(bytes);
    has(0, b"\x89PNG\r\n\x1a\n")
        || has(0, b"\xff\xd8\xff")
        || has(0, b"GIF87a")
        || has(0, b"GIF89a")
        || has(0, b"RIFF") && has(8, b"WEBP")
        || has(0, b"BM") && has(6, &[0; 4])
        || has(0, b"II*\0")
        || has(0, b"MM\0*")
        || has(4, b"ftyp") && [&b"heic"[..], b"heix", b"hevc", b"mif1", b"msf1", b"avif", b"avis"].iter().any(|brand| has(8, brand))
}

/// The bytes of a picture, for the window to draw. A file that has the name of a picture and begins like something else
/// is not read any further: nothing but a picture ever leaves through here.
pub fn picture(path: &Path) -> Result<Vec<u8>, &'static str> {
    if !named_as_picture(path) || !fs::metadata(path).is_ok_and(|about| about.is_file()) {
        return Err("noPicture");
    }
    let mut file = File::open(path).map_err(|_| "unread")?;
    let mut bytes = Vec::new();
    Read::by_ref(&mut file).take(START).read_to_end(&mut bytes).map_err(|_| "unread")?;
    if !is_picture(&bytes) {
        return Err("noPicture");
    }
    // One byte more than it may have, so that one that grows meanwhile is seen.
    file.take(PICTURE_MOST + 1 - START).read_to_end(&mut bytes).map_err(|_| "unread")?;
    if bytes.len() as u64 > PICTURE_MOST {
        return Err("tooLarge");
    }
    Ok(bytes)
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub name: String,
    pub folder: bool,
}

/// What stands in a folder: the first names, and how many more there are.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Inside {
    pub names: Vec<Entry>,
    pub more: usize,
}

/// The names in a folder, the folders first, and nothing when it cannot be read. Only the names: no file in it is opened.
pub fn inside(folder: &Path, most: usize) -> Option<Inside> {
    let mut names: Vec<Entry> = fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|entry| Entry { name: entry.file_name().to_string_lossy().into_owned(), folder: entry.file_type().is_ok_and(|kind| kind.is_dir()) })
        .collect();
    names.sort_by(|a, b| b.folder.cmp(&a.folder).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())).then_with(|| a.name.cmp(&b.name)));
    let more = names.len().saturating_sub(most);
    names.truncate(most);
    Some(Inside { names, more })
}

/// A name for a file of the app's own: letters, digits, and `.`, `-` and `_`. Whatever else it was given, it is one
/// name, and no way out of the folder.
fn plain(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let (stem, end) = match name.rsplit_once('.') {
        Some((stem, end)) if (1..=8).contains(&end.len()) && end.chars().all(|c| c.is_ascii_alphanumeric()) => (stem, Some(end)),
        _ => (name, None),
    };
    let stem: String = stem.chars().map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '-' }).collect();
    // The last characters, as they tell two names apart more often than the first.
    let cut = stem.chars().count().saturating_sub(60);
    let stem: String = stem.chars().skip(cut).collect();
    let stem = match stem.trim_matches(['-', '.']) {
        "" => "pasted",
        stem => stem,
    };
    end.map_or_else(|| stem.to_string(), |end| format!("{stem}.{end}"))
}

/// Removes what was pasted longer ago than `KEPT_FOR`. Only files, and only in this folder, which is the app's own.
pub fn forget_old(folder: &Path, now: SystemTime) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let old = entry.metadata().is_ok_and(|about| about.is_file() && about.modified().is_ok_and(|at| now.duration_since(at).is_ok_and(|ago| ago > KEPT_FOR)));
        if old {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(unix)]
fn new_file(file: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    // Only for the user: what is pasted can be a picture of anything on their screen.
    File::options().write(true).create_new(true).mode(0o600).open(file)
}
#[cfg(not(unix))]
fn new_file(file: &Path) -> io::Result<File> {
    File::options().write(true).create_new(true).open(file)
}

/// Keeps what was pasted as a new file in `folder`, which is the app's own, and tells its path. What was kept there
/// long ago makes room. `name`: what the page calls it; the file gets a plain name with the time before it.
pub fn keep(folder: &Path, name: &str, bytes: &[u8], now: SystemTime) -> Result<PathBuf, &'static str> {
    if bytes.is_empty() {
        return Err("unkept");
    }
    if bytes.len() > KEEP_MOST {
        return Err("tooLarge");
    }
    fs::create_dir_all(folder).map_err(|_| "unkept")?;
    forget_old(folder, now);
    let (stamp, name) = (now.duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis()), plain(name));
    for n in 0..100 {
        let file = folder.join(if n == 0 { format!("{stamp}-{name}") } else { format!("{stamp}-{n}-{name}") });
        match new_file(&file) {
            Ok(mut made) => {
                if made.write_all(bytes).is_ok() {
                    return Ok(file);
                }
                // Half a file is no file that an agent should be told of.
                drop(made);
                let _ = fs::remove_file(&file);
                return Err("unkept");
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err("unkept"),
        }
    }
    Err("unkept")
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR and the rest";

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_file_a_folder_and_a_picture_are_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        fs::create_dir(base.join("src")).unwrap();
        fs::write(base.join("notes.txt"), "four").unwrap();
        fs::write(base.join("Shot 1.PNG"), PNG).unwrap();
        let told = |name: &str| describe(&base.join(name)).map(|a| (a.name, a.kind, a.size));
        assert_eq!(told("src"), Some(("src".into(), Kind::Folder, None)));
        assert_eq!(told("notes.txt"), Some(("notes.txt".into(), Kind::File, Some(4))));
        assert_eq!(told("Shot 1.PNG"), Some(("Shot 1.PNG".into(), Kind::Picture, Some(PNG.len() as u64))), "by its name, whatever its letters");
        assert_eq!(describe(&base.join("src")).unwrap().path, base.join("src").to_str().unwrap(), "the path is the one that was given");
    }

    /// The path is typed on the input line of a tool. One that is not whole would be read from the tool's folder, and a
    /// line end in a name would send the message in the middle.
    #[test]
    fn what_is_not_there_or_cannot_be_typed_is_not_attached() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        fs::write(base.join("there"), "").unwrap();
        assert!(describe(&base.join("there")).is_some());
        assert_eq!(describe(&base.join("gone")), None);
        assert_eq!(describe(Path::new("there")), None, "a path that is not whole");
        assert_eq!(describe(Path::new("")), None);
        #[cfg(unix)]
        {
            fs::write(base.join("two\nlines"), "").unwrap();
            assert_eq!(describe(&base.join("two\nlines")), None);
        }
    }

    /// The user can attach any file, and the window asks for a picture of it by its name. A key that someone has called
    /// `key.png` must not come out of here.
    #[test]
    fn only_what_begins_like_a_picture_and_is_named_like_one_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str, bytes: &[u8]| {
            fs::write(dir.path().join(name), bytes).unwrap();
            picture(&dir.path().join(name))
        };
        assert_eq!(at("shot.png", PNG).as_deref(), Ok(PNG));
        assert_eq!(at("photo.JPG", b"\xff\xd8\xff\xe0 and so on").as_deref(), Ok(&b"\xff\xd8\xff\xe0 and so on"[..]));
        assert_eq!(at("moving.gif", b"GIF89a..").map(|bytes| bytes.len()), Ok(8));
        assert_eq!(at("small.webp", b"RIFF\x10\0\0\0WEBPVP8 ").map(|bytes| bytes.len()), Ok(16));
        assert_eq!(at("old.bmp", b"BM\x10\0\0\0\0\0\0\0\x36\0\0\0").map(|bytes| bytes.len()), Ok(14));
        assert_eq!(at("phone.heic", b"\0\0\0\x18ftypheic\0\0\0\0").map(|bytes| bytes.len()), Ok(16));
        assert_eq!(at("key.png", b"-----BEGIN OPENSSH PRIVATE KEY-----\n"), Err("noPicture"));
        assert_eq!(at("BMW.bmp", b"BMW is a car"), Err("noPicture"));
        assert_eq!(at("empty.png", b""), Err("noPicture"));
        assert_eq!(at("id_rsa", PNG), Err("noPicture"), "nor a picture under another name");
        assert_eq!(picture(&dir.path().join("gone.png")), Err("noPicture"));
        fs::create_dir(dir.path().join("folder.png")).unwrap();
        assert_eq!(picture(&dir.path().join("folder.png")), Err("noPicture"));
    }

    #[test]
    fn a_picture_that_is_too_large_is_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("huge.png");
        fs::write(&file, PNG).unwrap();
        File::options().write(true).open(&file).unwrap().set_len(PICTURE_MOST).unwrap();
        assert_eq!(picture(&file).map(|bytes| bytes.len() as u64), Ok(PICTURE_MOST));
        File::options().write(true).open(&file).unwrap().set_len(PICTURE_MOST + 1).unwrap();
        assert_eq!(picture(&file), Err("tooLarge"));
    }

    #[test]
    fn the_names_in_a_folder_come_with_the_folders_first_and_say_how_many_more_there_are() {
        let dir = tempfile::tempdir().unwrap();
        for folder in ["src", "Docs"] {
            fs::create_dir(dir.path().join(folder)).unwrap();
        }
        for file in ["b.txt", "A.txt", ".hidden", "c.txt"] {
            fs::write(dir.path().join(file), "not read").unwrap();
        }
        let entry = |name: &str, folder| Entry { name: name.into(), folder };
        let all = [entry("Docs", true), entry("src", true), entry(".hidden", false), entry("A.txt", false), entry("b.txt", false), entry("c.txt", false)];
        assert_eq!(inside(dir.path(), 200), Some(Inside { names: all.into(), more: 0 }));
        assert_eq!(inside(dir.path(), 3), Some(Inside { names: vec![entry("Docs", true), entry("src", true), entry(".hidden", false)], more: 3 }));
        assert_eq!(inside(&dir.path().join("b.txt"), 200), None, "a file has nothing in it to list");
        assert_eq!(inside(&dir.path().join("gone"), 200), None);
    }

    #[test]
    fn what_is_pasted_is_kept_under_a_plain_name_that_is_new() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("pasted");
        let now = UNIX_EPOCH + Duration::from_millis(1_700_000_000_123);
        let keep = |name: &str| keep(&folder, name, PNG, now).unwrap().file_name().unwrap().to_str().unwrap().to_string();
        assert_eq!(keep("image.png"), "1700000000123-image.png");
        assert_eq!(keep("image.png"), "1700000000123-1-image.png", "nothing is written over");
        assert_eq!(keep("Screenshot 2026-12-31 at 20.52.59.png"), "1700000000123-Screenshot-2026-12-31-at-20.52.59.png");
        assert_eq!(keep("../../.ssh/authorized_keys"), "1700000000123-authorized_keys", "a name is no way out of the folder");
        assert_eq!(keep("..\\..\\evil.exe"), "1700000000123-evil.exe");
        assert_eq!(keep("圖片 一.png"), "1700000000123-圖片-一.png");
        assert_eq!(keep("; rm -rf ~ #.png"), "1700000000123-rm--rf.png");
        assert_eq!(keep(""), "1700000000123-pasted");
        assert_eq!(keep("...png"), "1700000000123-pasted.png");
        assert_eq!(keep(&format!("{}.jpeg", "x".repeat(300))), format!("1700000000123-{}.jpeg", "x".repeat(60)));
        assert_eq!(fs::read(folder.join("1700000000123-image.png")).unwrap(), PNG);
        assert_eq!(names(dir.path()), ["pasted"], "all of it is in the one folder");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(folder.join("1700000000123-image.png")).unwrap().permissions().mode() & 0o777, 0o600, "only the user reads it");
        }
    }

    #[test]
    fn nothing_and_too_much_are_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(keep(dir.path(), "none.png", b"", SystemTime::now()), Err("unkept"));
        assert_eq!(keep(dir.path(), "much.png", &vec![0; KEEP_MOST + 1], SystemTime::now()), Err("tooLarge"));
        assert_eq!(names(dir.path()), [""; 0]);
        fs::write(dir.path().join("file"), "").unwrap();
        assert_eq!(keep(&dir.path().join("file"), "a.png", PNG, SystemTime::now()), Err("unkept"), "where no folder can be");
    }

    #[test]
    fn what_was_pasted_long_ago_makes_room_and_nothing_else_does() {
        let dir = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        let old = keep(dir.path(), "old.png", PNG, now).unwrap();
        fs::create_dir(dir.path().join("a folder")).unwrap();
        let soon = keep(dir.path(), "soon.png", PNG, now + KEPT_FOR - Duration::from_secs(60)).unwrap();
        assert!(old.exists() && soon.exists(), "nothing is old yet");
        let later = keep(dir.path(), "later.png", PNG, now + KEPT_FOR + Duration::from_secs(60)).unwrap();
        assert!(!old.exists() && !soon.exists(), "both were written at the real time, which is long ago then");
        assert!(later.exists() && dir.path().join("a folder").exists());
    }
}
